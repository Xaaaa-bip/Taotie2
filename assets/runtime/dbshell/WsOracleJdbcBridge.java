// ws-next Oracle JDBC fallback bridge (Java 5 compatible, runs with ojdbc5.jar).
//
// Used only when the pure-Rust oracle driver cannot connect (e.g. Oracle 10g/11g).
// Protocol over stdin/stdout: each frame is [u32 big-endian length][1 byte op][body].
// Response frame: [u32 length][1 byte status (0 ok, 1 error)][body].
//   op 1 connect:  body = string(url) + string(user) + string(pass)
//   op 2 execute:  body = UTF-8 SQL/DDL/PLSQL text
//   op 3 query:    body = string(sql) + i32 param_len (-1 for none) + param bytes
//                  response = u32 rowCount + per row [i32 len (-1 null) + UTF-8 bytes]
//   op 4 blob call: body = raw request bytes; response = raw WSN_DB_CALL response bytes
//   op 5 quit
// Strings in op 1/3 are [u32 byte-length][UTF-8 bytes].
import java.io.BufferedInputStream;
import java.io.BufferedOutputStream;
import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.DataOutputStream;
import java.io.EOFException;
import java.io.IOException;
import java.io.OutputStream;
import java.sql.Blob;
import java.sql.Connection;
import java.sql.DriverManager;
import java.sql.PreparedStatement;
import java.sql.ResultSet;
import java.sql.SQLException;
import java.sql.Statement;
import java.util.ArrayList;
import oracle.sql.BLOB;

public class WsOracleJdbcBridge {
    public static void main(String[] args) {
        DataInputStream in = new DataInputStream(new BufferedInputStream(System.in));
        DataOutputStream out = new DataOutputStream(new BufferedOutputStream(System.out));
        Connection conn = null;
        while (true) {
            int frameLen;
            try {
                frameLen = in.readInt();
            } catch (EOFException eof) {
                break;
            } catch (Throwable t) {
                break;
            }
            if (frameLen < 1) {
                break;
            }
            byte[] frame = new byte[frameLen];
            try {
                in.readFully(frame);
            } catch (Throwable t) {
                break;
            }
            int op = frame[0] & 0xff;
            byte[] body = new byte[frameLen - 1];
            System.arraycopy(frame, 1, body, 0, body.length);
            try {
                if (op == 1) {
                    int[] off = new int[] { 0 };
                    String url = readString(body, off);
                    String user = readString(body, off);
                    String pass = readString(body, off);
                    Class.forName("oracle.jdbc.OracleDriver");
                    DriverManager.setLoginTimeout(15);
                    conn = DriverManager.getConnection(url, user, pass);
                    sendOk(out, new byte[0]);
                } else if (op == 2) {
                    if (conn == null) {
                        throw new SQLException("not connected");
                    }
                    String sql = new String(body, "UTF-8");
                    Statement st = conn.createStatement();
                    try {
                        st.execute(sql);
                    } finally {
                        try {
                            st.close();
                        } catch (Throwable ignore) {
                        }
                    }
                    sendOk(out, new byte[0]);
                } else if (op == 3) {
                    if (conn == null) {
                        throw new SQLException("not connected");
                    }
                    int[] off = new int[] { 0 };
                    String sql = readString(body, off);
                    int plen = readInt(body, off[0]);
                    off[0] += 4;
                    String param = null;
                    if (plen >= 0) {
                        param = new String(body, off[0], plen, "UTF-8");
                        off[0] += plen;
                    }
                    String jsql = sql.replaceAll(":1\\b", "?");
                    PreparedStatement ps = conn.prepareStatement(jsql);
                    try {
                        if (param != null && jsql.indexOf('?') >= 0) {
                            ps.setString(1, param);
                        }
                        ResultSet rs = ps.executeQuery();
                        ArrayList values = new ArrayList();
                        try {
                            while (rs.next()) {
                                values.add(rs.getString(1));
                            }
                        } finally {
                            try {
                                rs.close();
                            } catch (Throwable ignore) {
                            }
                        }
                        sendOk(out, packRows(values));
                    } finally {
                        try {
                            ps.close();
                        } catch (Throwable ignore) {
                        }
                    }
                } else if (op == 4) {
                    if (conn == null) {
                        throw new SQLException("not connected");
                    }
                    BLOB blob = BLOB.createTemporary(conn, true, BLOB.DURATION_SESSION);
                    byte[] result;
                    try {
                        OutputStream os = blob.getBinaryOutputStream();
                        os.write(body);
                        os.close();
                        PreparedStatement ps = conn.prepareStatement("SELECT WSN_DB_CALL(?) FROM dual");
                        try {
                            Blob jb = (Blob) blob;
                            ps.setBlob(1, jb);
                            ResultSet rs = ps.executeQuery();
                            try {
                                if (!rs.next()) {
                                    throw new SQLException("WSN_DB_CALL returned no row");
                                }
                                Blob outBlob = rs.getBlob(1);
                                if (outBlob == null) {
                                    result = new byte[0];
                                } else {
                                    long len = outBlob.length();
                                    result = outBlob.getBytes(1L, (int) len);
                                }
                            } finally {
                                try {
                                    rs.close();
                                } catch (Throwable ignore) {
                                }
                            }
                        } finally {
                            try {
                                ps.close();
                            } catch (Throwable ignore) {
                            }
                        }
                    } finally {
                        try {
                            blob.freeTemporary();
                        } catch (Throwable ignore) {
                        }
                    }
                    sendOk(out, result == null ? new byte[0] : result);
                } else if (op == 5) {
                    break;
                } else {
                    throw new SQLException("unknown bridge op: " + op);
                }
            } catch (Throwable t) {
                String msg = t.getClass().getName() + ": " + String.valueOf(t.getMessage());
                try {
                    sendError(out, msg);
                } catch (Throwable ignore) {
                    break;
                }
                if (op == 1) {
                    conn = null;
                }
            }
        }
        if (conn != null) {
            try {
                conn.close();
            } catch (Throwable ignore) {
            }
        }
    }

    private static int readInt(byte[] data, int off) {
        return ((data[off] & 0xff) << 24)
                | ((data[off + 1] & 0xff) << 16)
                | ((data[off + 2] & 0xff) << 8)
                | (data[off + 3] & 0xff);
    }

    private static String readString(byte[] data, int[] off) throws Exception {
        int len = readInt(data, off[0]);
        off[0] += 4;
        if (len < 0 || off[0] + len > data.length) {
            throw new IOException("invalid string length in bridge frame");
        }
        String s = new String(data, off[0], len, "UTF-8");
        off[0] += len;
        return s;
    }

    private static byte[] packRows(ArrayList values) throws IOException {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        DataOutputStream dos = new DataOutputStream(bos);
        dos.writeInt(values.size());
        for (int i = 0; i < values.size(); i++) {
            String v = (String) values.get(i);
            if (v == null) {
                dos.writeInt(-1);
            } else {
                byte[] b = v.getBytes("UTF-8");
                dos.writeInt(b.length);
                dos.write(b);
            }
        }
        dos.flush();
        return bos.toByteArray();
    }

    private static void sendOk(DataOutputStream out, byte[] body) throws IOException {
        out.writeInt(body.length + 1);
        out.writeByte(0);
        out.write(body);
        out.flush();
    }

    private static void sendError(DataOutputStream out, String message) throws IOException {
        byte[] body = message == null ? new byte[0] : message.getBytes("UTF-8");
        out.writeInt(body.length + 1);
        out.writeByte(1);
        out.write(body);
        out.flush();
    }
}
