using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Net.Sockets;
using System.Reflection;
using System.Text;
using System.Threading;

namespace Kx7Qm
{
    /// <summary>Target-side HTTP proxy (absolute-URI forwarding + CONNECT tunnel).</summary>
    public sealed class HttpProxyModule
    {
        private sealed class Server
        {
            public string Bind;
            public int Port;
            public TcpListener Listener;
            public volatile bool Running;
            public int Active;
            public readonly List<TcpClient> Clients = new List<TcpClient>();
        }

        private static readonly Dictionary<int, Server> SERVERS = new Dictionary<int, Server>();
        private static readonly object Sync = new object();

        public object info(IDictionary<string, object> args)
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            o["success"] = true;
            o["module"] = "http_proxy";
            o["typeName"] = "HttpProxyModule";
            o["supports"] = new string[] { "info", "start", "stop", "status", "list" };
            o["modes"] = new string[] { "http-forward", "CONNECT" };
            return o;
        }

        public object start(IDictionary<string, object> args)
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            try
            {
                int port = (int)Util.LongArg(args, new string[] { "port", "listenPort" }, 0);
                if (port <= 0 || port > 65535) throw new ArgumentException("port is required (1..65535)");
                string bind = Util.StrArg(args, new string[] { "bind", "host", "listenAddress" }, "127.0.0.1");
                lock (Sync)
                {
                    if (SERVERS.ContainsKey(port)) throw new InvalidOperationException("http_proxy already listening on port " + port);
                    Server srv = new Server();
                    srv.Bind = bind;
                    srv.Port = port;
                    srv.Listener = new TcpListener(IPAddress.Parse(bind), port);
                    srv.Listener.Start();
                    srv.Running = true;
                    Thread t = new Thread(delegate() { AcceptLoop(srv); });
                    t.IsBackground = true;
                    t.Start();
                    SERVERS[port] = srv;
                }
                o["success"] = true;
                o["bind"] = bind;
                o["port"] = port;
                o["listen"] = bind + ":" + port;
                return o;
            }
            catch (Exception ex)
            {
                o["success"] = false;
                o["error"] = ex.Message;
                o["message"] = ex.Message;
                return o;
            }
        }

        public object stop(IDictionary<string, object> args)
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            int port = (int)Util.LongArg(args, new string[] { "port" }, 0);
            lock (Sync)
            {
                Server srv = null;
                if (port > 0)
                {
                    if (SERVERS.ContainsKey(port)) { srv = SERVERS[port]; SERVERS.Remove(port); }
                }
                else if (SERVERS.Count > 0)
                {
                    foreach (int k in SERVERS.Keys) { port = k; break; }
                    srv = SERVERS[port];
                    SERVERS.Remove(port);
                }
                if (srv == null)
                {
                    o["success"] = false;
                    o["error"] = "no http_proxy server running" + (port > 0 ? " on port " + port : "");
                    return o;
                }
                srv.Running = false;
                try { srv.Listener.Stop(); } catch (Exception) { }
                lock (srv.Clients)
                {
                    for (int i = 0; i < srv.Clients.Count; i++) { try { srv.Clients[i].Close(); } catch (Exception) { } }
                    srv.Clients.Clear();
                }
                o["success"] = true;
                o["stoppedPort"] = port;
                return o;
            }
        }

        public object status(IDictionary<string, object> args) { return List(); }
        public object list(IDictionary<string, object> args) { return List(); }

        private static object List()
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            List<object> list = new List<object>();
            lock (Sync)
            {
                foreach (KeyValuePair<int, Server> kv in SERVERS)
                {
                    Dictionary<string, object> item = new Dictionary<string, object>();
                    item["port"] = kv.Key;
                    item["bind"] = kv.Value.Bind;
                    item["activeConnections"] = kv.Value.Active;
                    list.Add(item);
                }
            }
            o["success"] = true;
            o["servers"] = list;
            o["count"] = list.Count;
            return o;
        }

        private static void AcceptLoop(Server srv)
        {
            while (srv.Running)
            {
                TcpClient client = null;
                try { client = srv.Listener.AcceptTcpClient(); }
                catch (Exception) { if (!srv.Running) break; continue; }
                try { client.NoDelay = true; } catch (Exception) { }
                lock (srv.Clients) { srv.Clients.Add(client); }
                Interlocked.Increment(ref srv.Active);
                Thread t = new Thread(delegate() { HandleClient(srv, client); });
                t.IsBackground = true;
                t.Start();
            }
        }

        private static void HandleClient(Server srv, TcpClient client)
        {
            TcpClient tunnel = null;
            try
            {
                NetworkStream cs = client.GetStream();
                byte[] headBytes;
                int headEnd;
                byte[] preBody;
                if (!ReadHeader(cs, out headBytes, out headEnd, out preBody)) return;
                string head = Encoding.ASCII.GetString(headBytes, 0, headEnd);
                string[] lines = head.Split(new string[] { "\r\n" }, StringSplitOptions.None);
                if (lines.Length == 0) return;
                string[] first = lines[0].Split(' ');
                if (first.Length < 3) return;
                string method = first[0];
                string target = first[1];
                Dictionary<string, string> headers = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
                for (int i = 1; i < lines.Length; i++)
                {
                    int c = lines[i].IndexOf(':');
                    if (c <= 0) continue;
                    headers[lines[i].Substring(0, c).Trim()] = lines[i].Substring(c + 1).Trim();
                }
                if (method.Equals("CONNECT", StringComparison.OrdinalIgnoreCase))
                {
                    string host; int port;
                    if (!SplitHostPort(target, 443, out host, out port))
                    {
                        WriteAscii(cs, "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
                        return;
                    }
                    tunnel = new TcpClient();
                    IAsyncResult ar = tunnel.BeginConnect(host, port, null, null);
                    if (!ar.AsyncWaitHandle.WaitOne(10000, false))
                    {
                        WriteAscii(cs, "HTTP/1.1 504 Gateway Timeout\r\nContent-Length: 0\r\n\r\n");
                        return;
                    }
                    tunnel.EndConnect(ar);
                    WriteAscii(cs, "HTTP/1.1 200 Connection Established\r\n\r\n");
                    NetworkStream ts = tunnel.GetStream();
                    Thread up = new Thread(delegate() { Copy(cs, ts); try { tunnel.Close(); } catch (Exception) { } });
                    up.IsBackground = true;
                    up.Start();
                    Copy(ts, cs);
                    return;
                }
                string url = target;
                if (!url.StartsWith("http://", StringComparison.OrdinalIgnoreCase))
                {
                    string hostHdr;
                    if (!headers.TryGetValue("Host", out hostHdr)) hostHdr = "";
                    if (!hostHdr.StartsWith("http://", StringComparison.OrdinalIgnoreCase)) hostHdr = "http://" + hostHdr;
                    url = hostHdr + (target.StartsWith("/") ? target : "/" + target);
                }
                int bodyLen = 0;
                string cl;
                if (headers.TryGetValue("Content-Length", out cl)) int.TryParse(cl, out bodyLen);
                if (bodyLen < 0 || bodyLen > 64 * 1024 * 1024) bodyLen = 0;
                MemoryStream body = new MemoryStream();
                if (preBody != null && preBody.Length > 0) body.Write(preBody, 0, preBody.Length);
                while (body.Length < bodyLen)
                {
                    int want = (int)Math.Min(8192, bodyLen - body.Length);
                    byte[] b = new byte[want];
                    int r = cs.Read(b, 0, want);
                    if (r <= 0) break;
                    body.Write(b, 0, r);
                }
                HttpWebRequest req = (HttpWebRequest)WebRequest.Create(url);
                req.Method = method;
                req.Timeout = 30000;
                req.ReadWriteTimeout = 30000;
                req.AllowAutoRedirect = false;
                req.KeepAlive = false;
                string v;
                if (headers.TryGetValue("Content-Type", out v)) req.ContentType = v;
                if (headers.TryGetValue("User-Agent", out v)) req.UserAgent = v;
                if (headers.TryGetValue("Referer", out v)) req.Referer = v;
                if (headers.TryGetValue("Accept", out v)) req.Accept = v;
                foreach (KeyValuePair<string, string> kv in headers)
                {
                    string k = kv.Key.ToLowerInvariant();
                    if (k == "host" || k == "connection" || k == "proxy-connection" || k == "content-length" || k == "transfer-encoding" || k == "content-type" || k == "user-agent" || k == "referer" || k == "accept") continue;
                    try { req.Headers[kv.Key] = kv.Value; } catch (Exception) { }
                }
                byte[] payload = body.ToArray();
                if (payload.Length > 0 || method == "POST" || method == "PUT" || method == "PATCH")
                {
                    req.ContentLength = payload.Length;
                    using (Stream rs = req.GetRequestStream()) { if (payload.Length > 0) rs.Write(payload, 0, payload.Length); }
                }
                HttpWebResponse resp = null;
                try { resp = (HttpWebResponse)req.GetResponse(); }
                catch (WebException we)
                {
                    resp = we.Response as HttpWebResponse;
                    if (resp == null) throw;
                }
                using (resp)
                {
                    MemoryStream rb = new MemoryStream();
                    using (Stream rs = resp.GetResponseStream())
                    {
                        if (rs != null)
                        {
                            byte[] buf = new byte[8192];
                            int n;
                            while ((n = rs.Read(buf, 0, buf.Length)) > 0) rb.Write(buf, 0, n);
                        }
                    }
                    byte[] rdata = rb.ToArray();
                    StringBuilder outHead = new StringBuilder();
                    outHead.Append("HTTP/1.1 ").Append((int)resp.StatusCode).Append(' ').Append(resp.StatusDescription ?? "").Append("\r\n");
                    for (int i = 0; i < resp.Headers.Count; i++)
                    {
                        string hk = resp.Headers.GetKey(i);
                        if (hk.Equals("Transfer-Encoding", StringComparison.OrdinalIgnoreCase) || hk.Equals("Content-Length", StringComparison.OrdinalIgnoreCase) || hk.Equals("Connection", StringComparison.OrdinalIgnoreCase)) continue;
                        outHead.Append(hk).Append(": ").Append(resp.Headers.Get(i)).Append("\r\n");
                    }
                    outHead.Append("Content-Length: ").Append(rdata.Length).Append("\r\nConnection: close\r\n\r\n");
                    byte[] hb = Encoding.ASCII.GetBytes(outHead.ToString());
                    cs.Write(hb, 0, hb.Length);
                    if (rdata.Length > 0) cs.Write(rdata, 0, rdata.Length);
                    cs.Flush();
                }
            }
            catch (Exception)
            {
            }
            finally
            {
                try { if (tunnel != null) tunnel.Close(); } catch (Exception) { }
                try { client.Close(); } catch (Exception) { }
                lock (srv.Clients) { srv.Clients.Remove(client); }
                Interlocked.Decrement(ref srv.Active);
            }
        }

        private static bool ReadHeader(NetworkStream ns, out byte[] all, out int headEnd, out byte[] preBody)
        {
            all = null; headEnd = -1; preBody = null;
            MemoryStream ms = new MemoryStream();
            byte[] buf = new byte[4096];
            while (ms.Length < 65536)
            {
                int r = ns.Read(buf, 0, buf.Length);
                if (r <= 0) return false;
                ms.Write(buf, 0, r);
                byte[] cur = ms.ToArray();
                all = cur;
                for (int i = 0; i + 3 < cur.Length; i++)
                {
                    if (cur[i] == 13 && cur[i + 1] == 10 && cur[i + 2] == 13 && cur[i + 3] == 10)
                    {
                        headEnd = i;
                        int extra = cur.Length - (i + 4);
                        preBody = new byte[extra];
                        if (extra > 0) Buffer.BlockCopy(cur, i + 4, preBody, 0, extra);
                        return true;
                    }
                }
            }
            return false;
        }

        private static bool SplitHostPort(string s, int defaultPort, out string host, out int port)
        {
            host = ""; port = defaultPort;
            if (string.IsNullOrEmpty(s)) return false;
            if (s.StartsWith("["))
            {
                int e = s.IndexOf(']');
                if (e < 0) return false;
                host = s.Substring(1, e - 1);
                if (e + 1 < s.Length && s[e + 1] == ':') int.TryParse(s.Substring(e + 2), out port);
                return host.Length > 0;
            }
            int c = s.LastIndexOf(':');
            if (c > 0)
            {
                host = s.Substring(0, c);
                if (!int.TryParse(s.Substring(c + 1), out port)) { port = defaultPort; host = s; }
                return host.Length > 0;
            }
            host = s;
            return true;
        }

        private static void WriteAscii(Stream s, string text)
        {
            byte[] b = Encoding.ASCII.GetBytes(text);
            s.Write(b, 0, b.Length);
            s.Flush();
        }

        private static void Copy(Stream from, Stream to)
        {
            try
            {
                byte[] buf = new byte[8192];
                int n;
                while ((n = from.Read(buf, 0, buf.Length)) > 0)
                {
                    to.Write(buf, 0, n);
                    to.Flush();
                }
            }
            catch (Exception)
            {
            }
        }
    }

    public static class ExtEntry
    {
        public static void Register()
        {
            Runtime.RegisterModule("http_proxy", new HttpProxyModule());
        }
    }
}
