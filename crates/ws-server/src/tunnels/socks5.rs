//! Standard SOCKS5 server (RFC 1928 + RFC 1929 username/password auth) and
//! client CONNECT helpers.

use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use ws_core::{Result, WsError};

use super::{
    is_transient_accept_error, relay_bidirectional, TargetAddr, TunnelConnector, TunnelRunState,
    TunnelStats, TunnelStatus,
};

pub const SOCKS_VERSION: u8 = 0x05;

pub const AUTH_NONE: u8 = 0x00;
pub const AUTH_USERPASS: u8 = 0x02;
pub const AUTH_NO_ACCEPTABLE: u8 = 0xFF;

pub const USERPASS_VERSION: u8 = 0x01;
pub const USERPASS_OK: u8 = 0x00;
pub const USERPASS_FAIL: u8 = 0x01;

pub const CMD_CONNECT: u8 = 0x01;

pub const ATYP_IPV4: u8 = 0x01;
pub const ATYP_DOMAIN: u8 = 0x03;
pub const ATYP_IPV6: u8 = 0x04;

pub const REP_SUCCEEDED: u8 = 0x00;
pub const REP_GENERAL_FAILURE: u8 = 0x01;
pub const REP_CONNECTION_NOT_ALLOWED: u8 = 0x02;
pub const REP_CONNECTION_REFUSED: u8 = 0x05;
pub const REP_TTL_EXPIRED: u8 = 0x06;
pub const REP_COMMAND_NOT_SUPPORTED: u8 = 0x07;
pub const REP_ADDRESS_TYPE_NOT_SUPPORTED: u8 = 0x08;

/// Username/password credentials for RFC 1929 subnegotiation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Socks5Credentials {
    pub username: String,
    pub password: String,
}

/// Configuration for the SOCKS5 listener.
#[derive(Debug, Clone, Default)]
pub struct Socks5Config {
    /// When `Some`, clients must authenticate using method `0x02` (RFC 1929).
    /// When `None`, clients use method `0x00` (no authentication).
    pub auth: Option<Socks5Credentials>,
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn error_to_reply(err: &WsError) -> u8 {
    match err {
        WsError::Io(io_err) => match io_err.kind() {
            std::io::ErrorKind::ConnectionRefused => REP_CONNECTION_REFUSED,
            std::io::ErrorKind::PermissionDenied => REP_CONNECTION_NOT_ALLOWED,
            std::io::ErrorKind::TimedOut => REP_TTL_EXPIRED,
            _ => REP_GENERAL_FAILURE,
        },
        _ => REP_GENERAL_FAILURE,
    }
}

fn zero_bind_addr() -> SocketAddr {
    SocketAddr::from(([0, 0, 0, 0], 0))
}

async fn write_reply<W: AsyncWrite + Unpin>(
    writer: &mut W,
    rep: u8,
    bind_addr: SocketAddr,
) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(22);
    buf.push(SOCKS_VERSION);
    buf.push(rep);
    buf.push(0x00); // RSV
    match bind_addr {
        SocketAddr::V4(v4) => {
            buf.push(ATYP_IPV4);
            buf.extend_from_slice(&v4.ip().octets());
            buf.extend_from_slice(&v4.port().to_be_bytes());
        }
        SocketAddr::V6(v6) => {
            buf.push(ATYP_IPV6);
            buf.extend_from_slice(&v6.ip().octets());
            buf.extend_from_slice(&v6.port().to_be_bytes());
        }
    }
    writer.write_all(&buf).await?;
    writer.flush().await
}

fn encode_target_addr(target: &TargetAddr, buf: &mut Vec<u8>) -> Result<()> {
    match target {
        TargetAddr::Ipv4(ip, port) => {
            buf.push(ATYP_IPV4);
            buf.extend_from_slice(&ip.octets());
            buf.extend_from_slice(&port.to_be_bytes());
        }
        TargetAddr::Ipv6(ip, port) => {
            buf.push(ATYP_IPV6);
            buf.extend_from_slice(&ip.octets());
            buf.extend_from_slice(&port.to_be_bytes());
        }
        TargetAddr::Domain(host, port) => {
            let bytes = host.as_bytes();
            if bytes.is_empty() || bytes.len() > 255 {
                return Err(WsError::Validation(format!(
                    "socks5: invalid domain length {}",
                    bytes.len()
                )));
            }
            buf.push(ATYP_DOMAIN);
            buf.push(bytes.len() as u8);
            buf.extend_from_slice(bytes);
            buf.extend_from_slice(&port.to_be_bytes());
        }
    }
    Ok(())
}

enum ReadAddrError {
    Io(std::io::Error),
    UnsupportedAtyp(u8),
    InvalidDomain,
}

async fn read_target_addr<R: AsyncRead + Unpin>(
    reader: &mut R,
    atyp: u8,
) -> std::result::Result<TargetAddr, ReadAddrError> {
    match atyp {
        ATYP_IPV4 => {
            let mut raw = [0u8; 6];
            reader
                .read_exact(&mut raw)
                .await
                .map_err(ReadAddrError::Io)?;
            let ip = Ipv4Addr::new(raw[0], raw[1], raw[2], raw[3]);
            let port = u16::from_be_bytes([raw[4], raw[5]]);
            Ok(TargetAddr::Ipv4(ip, port))
        }
        ATYP_DOMAIN => {
            let len = reader.read_u8().await.map_err(ReadAddrError::Io)? as usize;
            if len == 0 {
                return Err(ReadAddrError::InvalidDomain);
            }
            let mut domain = vec![0u8; len];
            reader
                .read_exact(&mut domain)
                .await
                .map_err(ReadAddrError::Io)?;
            let mut port_buf = [0u8; 2];
            reader
                .read_exact(&mut port_buf)
                .await
                .map_err(ReadAddrError::Io)?;
            let host = String::from_utf8(domain).map_err(|_| ReadAddrError::InvalidDomain)?;
            let port = u16::from_be_bytes(port_buf);
            Ok(TargetAddr::Domain(host, port))
        }
        ATYP_IPV6 => {
            let mut raw = [0u8; 18];
            reader
                .read_exact(&mut raw)
                .await
                .map_err(ReadAddrError::Io)?;
            let mut ip_bytes = [0u8; 16];
            ip_bytes.copy_from_slice(&raw[..16]);
            let ip = Ipv6Addr::from(ip_bytes);
            let port = u16::from_be_bytes([raw[16], raw[17]]);
            Ok(TargetAddr::Ipv6(ip, port))
        }
        other => Err(ReadAddrError::UnsupportedAtyp(other)),
    }
}

/// Perform the server side of a SOCKS5 session on `stream`, connecting upstream via `connector`
/// and relaying data until completion or shutdown.
pub async fn handle_socks5_stream<S>(
    mut stream: S,
    bind_addr: SocketAddr,
    config: &Socks5Config,
    connector: Arc<dyn TunnelConnector>,
    stats: Arc<TunnelStats>,
    shutdown: watch::Receiver<bool>,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    // 1. Method negotiation (RFC 1928 §3)
    let mut greeting = [0u8; 2];
    stream.read_exact(&mut greeting).await?;
    if greeting[0] != SOCKS_VERSION {
        return Err(WsError::Transport(format!(
            "socks5: unsupported protocol version 0x{:02x}",
            greeting[0]
        )));
    }
    let nmethods = greeting[1] as usize;
    let mut methods = vec![0u8; nmethods];
    if nmethods > 0 {
        stream.read_exact(&mut methods).await?;
    }

    match &config.auth {
        Some(expected) => {
            if !methods.contains(&AUTH_USERPASS) {
                let _ = stream.write_all(&[SOCKS_VERSION, AUTH_NO_ACCEPTABLE]).await;
                let _ = stream.flush().await;
                return Err(WsError::Transport(
                    "socks5: client did not offer username/password auth".into(),
                ));
            }
            stream.write_all(&[SOCKS_VERSION, AUTH_USERPASS]).await?;
            stream.flush().await?;

            // 2. Username/password subnegotiation (RFC 1929 §2)
            let mut header = [0u8; 2];
            stream.read_exact(&mut header).await?;
            let sub_ver = header[0];
            let ulen = header[1] as usize;
            let mut uname = vec![0u8; ulen];
            if ulen > 0 {
                stream.read_exact(&mut uname).await?;
            }
            let plen = stream.read_u8().await? as usize;
            let mut passwd = vec![0u8; plen];
            if plen > 0 {
                stream.read_exact(&mut passwd).await?;
            }

            let ok = sub_ver == USERPASS_VERSION
                && ct_eq(&uname, expected.username.as_bytes())
                && ct_eq(&passwd, expected.password.as_bytes());
            if !ok {
                let _ = stream.write_all(&[USERPASS_VERSION, USERPASS_FAIL]).await;
                let _ = stream.flush().await;
                return Err(WsError::Transport("socks5: authentication failed".into()));
            }
            stream.write_all(&[USERPASS_VERSION, USERPASS_OK]).await?;
            stream.flush().await?;
        }
        None => {
            if !methods.contains(&AUTH_NONE) {
                let _ = stream.write_all(&[SOCKS_VERSION, AUTH_NO_ACCEPTABLE]).await;
                let _ = stream.flush().await;
                return Err(WsError::Transport(
                    "socks5: client did not offer no-auth method".into(),
                ));
            }
            stream.write_all(&[SOCKS_VERSION, AUTH_NONE]).await?;
            stream.flush().await?;
        }
    }

    // 3. Request header & target parsing (RFC 1928 §4)
    let mut req_head = [0u8; 4];
    stream.read_exact(&mut req_head).await?;
    let [ver, cmd, rsv, atyp] = req_head;
    if ver != SOCKS_VERSION {
        return Err(WsError::Transport(format!(
            "socks5: invalid request version 0x{ver:02x}"
        )));
    }
    if rsv != 0x00 {
        let _ = write_reply(&mut stream, REP_GENERAL_FAILURE, zero_bind_addr()).await;
        return Err(WsError::Transport(format!(
            "socks5: non-zero reserved field 0x{rsv:02x}"
        )));
    }

    let target = match read_target_addr(&mut stream, atyp).await {
        Ok(addr) => addr,
        Err(ReadAddrError::UnsupportedAtyp(a)) => {
            let _ = write_reply(
                &mut stream,
                REP_ADDRESS_TYPE_NOT_SUPPORTED,
                zero_bind_addr(),
            )
            .await;
            return Err(WsError::Transport(format!(
                "socks5: unsupported address type 0x{a:02x}"
            )));
        }
        Err(ReadAddrError::InvalidDomain) => {
            let _ = write_reply(&mut stream, REP_GENERAL_FAILURE, zero_bind_addr()).await;
            return Err(WsError::Transport(
                "socks5: invalid domain in request".into(),
            ));
        }
        Err(ReadAddrError::Io(e)) => return Err(WsError::Io(e)),
    };

    if cmd != CMD_CONNECT {
        let _ = write_reply(&mut stream, REP_COMMAND_NOT_SUPPORTED, zero_bind_addr()).await;
        return Err(WsError::Transport(format!(
            "socks5: unsupported command 0x{cmd:02x}"
        )));
    }

    // 4. Connect upstream & send reply (RFC 1928 §6)
    let upstream = match connector.connect_target(&target).await {
        Ok(up) => up,
        Err(e) => {
            let rep = error_to_reply(&e);
            let _ = write_reply(&mut stream, rep, zero_bind_addr()).await;
            return Err(e);
        }
    };

    write_reply(&mut stream, REP_SUCCEEDED, bind_addr).await?;

    // 5. Bidirectional copy
    relay_bidirectional(stream, upstream, stats, shutdown).await
}

pub(crate) async fn run_socks5_listener(
    listener: TcpListener,
    bind_addr: SocketAddr,
    config: Socks5Config,
    connector: Arc<dyn TunnelConnector>,
    stats: Arc<TunnelStats>,
    mut shutdown: watch::Receiver<bool>,
    run_state: Arc<Mutex<TunnelRunState>>,
) {
    let config = Arc::new(config);
    loop {
        let accepted = tokio::select! {
            _ = shutdown.wait_for(|&stopped| stopped) => break,
            res = listener.accept() => res,
        };
        match accepted {
            Ok((stream, _peer)) => {
                let _ = stream.set_nodelay(true);
                let cfg = config.clone();
                let conn = connector.clone();
                let st = stats.clone();
                let sd = shutdown.clone();
                tokio::spawn(async move {
                    let _ = handle_socks5_stream(stream, bind_addr, &cfg, conn, st, sd).await;
                });
            }
            Err(e) => {
                if is_transient_accept_error(&e) {
                    continue;
                }
                if let Ok(mut s) = run_state.lock() {
                    s.status = TunnelStatus::Error;
                    s.error = Some(e.to_string());
                }
                break;
            }
        }
    }
}

/// Client-side SOCKS5 CONNECT handshake helper over an existing stream (no-auth or username/password).
///
/// Returns the server's bound address (`BND.ADDR` + `BND.PORT`) on success.
pub async fn client_handshake<S>(
    stream: &mut S,
    target: &TargetAddr,
    auth: Option<&Socks5Credentials>,
) -> Result<TargetAddr>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    // 1. Send greeting
    if auth.is_some() {
        stream
            .write_all(&[SOCKS_VERSION, 0x02, AUTH_NONE, AUTH_USERPASS])
            .await?;
    } else {
        stream.write_all(&[SOCKS_VERSION, 0x01, AUTH_NONE]).await?;
    }
    stream.flush().await?;

    // 2. Read chosen method
    let mut chosen = [0u8; 2];
    stream.read_exact(&mut chosen).await?;
    if chosen[0] != SOCKS_VERSION {
        return Err(WsError::Transport(format!(
            "socks5 client: unexpected server version 0x{:02x}",
            chosen[0]
        )));
    }

    match chosen[1] {
        AUTH_NONE => {}
        AUTH_USERPASS => {
            let creds = auth.ok_or_else(|| {
                WsError::Transport(
                    "socks5 client: server selected userpass without credentials".into(),
                )
            })?;
            let ubytes = creds.username.as_bytes();
            let pbytes = creds.password.as_bytes();
            if ubytes.len() > 255 || pbytes.len() > 255 {
                return Err(WsError::Validation(
                    "socks5 client: credentials exceed 255 bytes".into(),
                ));
            }
            let mut auth_req = Vec::with_capacity(3 + ubytes.len() + pbytes.len());
            auth_req.push(USERPASS_VERSION);
            auth_req.push(ubytes.len() as u8);
            auth_req.extend_from_slice(ubytes);
            auth_req.push(pbytes.len() as u8);
            auth_req.extend_from_slice(pbytes);
            stream.write_all(&auth_req).await?;
            stream.flush().await?;

            let mut auth_resp = [0u8; 2];
            stream.read_exact(&mut auth_resp).await?;
            if auth_resp[0] != USERPASS_VERSION || auth_resp[1] != USERPASS_OK {
                return Err(WsError::Transport(format!(
                    "socks5 client: authentication rejected (status 0x{:02x})",
                    auth_resp[1]
                )));
            }
        }
        AUTH_NO_ACCEPTABLE => {
            return Err(WsError::Transport(
                "socks5 client: no acceptable authentication method".into(),
            ));
        }
        other => {
            return Err(WsError::Transport(format!(
                "socks5 client: unsupported auth method 0x{other:02x}"
            )));
        }
    }

    // 3. Send CONNECT request
    let mut req = Vec::with_capacity(32);
    req.push(SOCKS_VERSION);
    req.push(CMD_CONNECT);
    req.push(0x00); // RSV
    encode_target_addr(target, &mut req)?;
    stream.write_all(&req).await?;
    stream.flush().await?;

    // 4. Read server reply
    let mut rep_head = [0u8; 4];
    stream.read_exact(&mut rep_head).await?;
    if rep_head[0] != SOCKS_VERSION {
        return Err(WsError::Transport(format!(
            "socks5 client: invalid reply version 0x{:02x}",
            rep_head[0]
        )));
    }
    let rep = rep_head[1];
    let atyp = rep_head[3];
    let bound = match read_target_addr(stream, atyp).await {
        Ok(addr) => addr,
        Err(ReadAddrError::UnsupportedAtyp(a)) => {
            return Err(WsError::Transport(format!(
                "socks5 client: unsupported reply atyp 0x{a:02x}"
            )));
        }
        Err(ReadAddrError::InvalidDomain) => {
            return Err(WsError::Transport(
                "socks5 client: invalid reply domain".into(),
            ));
        }
        Err(ReadAddrError::Io(e)) => return Err(WsError::Io(e)),
    };

    if rep != REP_SUCCEEDED {
        return Err(WsError::Transport(format!(
            "socks5 client: CONNECT failed with reply code 0x{rep:02x}"
        )));
    }

    Ok(bound)
}

/// Connect to a SOCKS5 proxy at `proxy_addr` and perform a CONNECT handshake to `target`.
pub async fn client_connect(
    proxy_addr: SocketAddr,
    target: &TargetAddr,
    auth: Option<&Socks5Credentials>,
) -> Result<TcpStream> {
    let mut stream = TcpStream::connect(proxy_addr).await?;
    let _ = stream.set_nodelay(true);
    let _ = client_handshake(&mut stream, target, auth).await?;
    Ok(stream)
}
