// Minimal ASP.NET local test host (Cassini-style, no IIS required).
// Usage: AspNetHost.exe <physicalDir> <port>
// Serves a single ASP.NET app directory via HttpListener + ApplicationHost.CreateApplicationHost.
using System;
using System.Collections.Generic;
using System.IO;
using System.Net;
using System.Text;
using System.Threading;
using System.Web;
using System.Web.Hosting;

public class AspNetHost
{
    private static string rootDir;
    private static int port;

    public class Host : MarshalByRefObject
    {
        public byte[] Process(string path, string query, string method, string contentType, byte[] body, string[] headerKeys, string[] headerVals, out int status, out string[] respHeaderKeys, out string[] respHeaderVals)
        {
            byte[] bodyCopy = body ?? new byte[0];
            PostWorkerRequest wr = new PostWorkerRequest(rootDir, path, query, method, contentType, bodyCopy, headerKeys, headerVals);
            HttpRuntime.ProcessRequest(wr);
            byte[] resp = DecodeChunked(wr.GetResponseBytes());
            status = wr.StatusCode;
            Dictionary<string, string> h = wr.ResponseHeaders;
            respHeaderKeys = new string[h.Count];
            respHeaderVals = new string[h.Count];
            int i = 0;
            foreach (KeyValuePair<string, string> kv in h)
            {
                respHeaderKeys[i] = kv.Key;
                respHeaderVals[i] = kv.Value;
                i++;
            }
            return resp;
        }
    }


    private static byte[] DecodeChunked(byte[] raw)
    {
        if (raw == null || raw.Length < 3) return raw;
        try
        {
            // Detect "<hex>[;ext]\r\n" chunk-size prefix.
            int i = 0;
            bool anyHex = false;
            while (i < raw.Length && raw[i] != 13)
            {
                int c = raw[i];
                if ((c >= '0' && c <= '9') || (c >= 'a' && c <= 'f') || (c >= 'A' && c <= 'F')) anyHex = true;
                else if (c == ';') break;
                else return raw;
                i++;
            }
            if (!anyHex || i + 1 >= raw.Length || raw[i] != 13 || raw[i + 1] != 10) return raw;
            MemoryStream ms = new MemoryStream();
            int pos = 0;
            bool sawTerminator = false;
            while (pos < raw.Length)
            {
                int crlf = -1;
                for (int k = pos; k + 1 < raw.Length; k++)
                {
                    if (raw[k] == 13 && raw[k + 1] == 10) { crlf = k; break; }
                }
                if (crlf < 0) break;
                string sizeHex = Encoding.ASCII.GetString(raw, pos, crlf - pos).Trim();
                int semi = sizeHex.IndexOf(';');
                if (semi >= 0) sizeHex = sizeHex.Substring(0, semi);
                int size;
                try { size = Convert.ToInt32(sizeHex, 16); } catch (Exception) { return raw; }
                int dataStart = crlf + 2;
                if (size == 0) { sawTerminator = true; break; }
                if (dataStart + size > raw.Length) return raw;
                ms.Write(raw, dataStart, size);
                pos = dataStart + size + 2;
            }
            return sawTerminator ? ms.ToArray() : raw;
        }
        catch (Exception)
        {
            return raw;
        }
    }

    public class PostWorkerRequest : SimpleWorkerRequest
    {
        private readonly string method;
        private readonly string contentType;
        private readonly byte[] body;
        private readonly string[] hk;
        private readonly string[] hv;
        private readonly MemoryStream outStream = new MemoryStream();
        private readonly Dictionary<string, string> respHeaders = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        private int statusCode = 200;
        private string statusDesc = "OK";
        private bool headersSent;

        public PostWorkerRequest(string appPhysicalDir, string page, string query, string method, string contentType, byte[] body, string[] hk, string[] hv)
            : base((page ?? "/").TrimStart('/'), query, TextWriter.Null)
        {
            this.method = method ?? "GET";
            this.contentType = contentType ?? "";
            this.body = body ?? new byte[0];
            this.hk = hk ?? new string[0];
            this.hv = hv ?? new string[0];
        }

        public override string GetHttpVerbName() { return method; }
        public override string GetHttpVersion() { return "HTTP/1.1"; }
        public override string GetLocalAddress() { return "127.0.0.1"; }
        public override int GetLocalPort() { return port; }
        public override string GetRemoteAddress() { return "127.0.0.1"; }
        public override int GetRemotePort() { return 50000; }
        public override string GetKnownRequestHeader(int index)
        {
            if (index == HeaderContentType) return contentType;
            if (index == HeaderContentLength) return body.Length.ToString();
            if (index == HeaderHost) return "127.0.0.1:" + port;
            if (index == HeaderConnection) return "close";
            return base.GetKnownRequestHeader(index);
        }
        public override string GetUnknownRequestHeader(string name)
        {
            for (int i = 0; i < hk.Length; i++)
            {
                if (string.Equals(hk[i], name, StringComparison.OrdinalIgnoreCase)) return hv[i];
            }
            return null;
        }
        public override string[][] GetUnknownRequestHeaders()
        {
            string[][] arr = new string[hk.Length][];
            for (int i = 0; i < hk.Length; i++) arr[i] = new string[] { hk[i], hv[i] };
            return arr;
        }
        public override byte[] GetPreloadedEntityBody() { return body; }
        public override int GetPreloadedEntityBodyLength() { return body.Length; }
        public override int GetTotalEntityBodyLength() { return body.Length; }
        public override bool IsEntireEntityBodyIsPreloaded() { return true; }
        public override int ReadEntityBody(byte[] buffer, int size) { return 0; }
        public override void SendStatus(int statusCode, string statusDescription)
        {
            this.statusCode = statusCode;
            this.statusDesc = statusDescription ?? "";
        }
        public override void SendKnownResponseHeader(int index, string value)
        {
            string name = GetKnownResponseHeaderName(index);
            if (!string.IsNullOrEmpty(name)) respHeaders[name] = value;
        }
        public override void SendUnknownResponseHeader(string name, string value)
        {
            if (!string.IsNullOrEmpty(name)) respHeaders[name] = value;
        }
        public override void SendResponseFromMemory(byte[] data, int length)
        {
            outStream.Write(data, 0, length);
        }
        public override void SendResponseFromMemory(IntPtr data, int length)
        {
            if (length > 0)
            {
                byte[] buf = new byte[length];
                System.Runtime.InteropServices.Marshal.Copy(data, buf, 0, length);
                outStream.Write(buf, 0, length);
            }
        }
        public override void SendResponseFromFile(string filename, long offset, long length) { }
        public override void SendResponseFromFile(IntPtr handle, long offset, long length) { }
        public override void FlushResponse(bool finalFlush) { headersSent = true; }
        public override void EndOfRequest() { }

        public int StatusCode { get { return statusCode; } }
        public Dictionary<string, string> ResponseHeaders { get { return respHeaders; } }
        public byte[] GetResponseBytes() { return outStream.ToArray(); }
    }

    private static Host hostProxy;
    private static readonly object hostLock = new object();

    private static Host GetHost()
    {
        lock (hostLock)
        {
            if (hostProxy == null)
            {
                hostProxy = (Host)ApplicationHost.CreateApplicationHost(typeof(Host), "/", rootDir);
            }
            return hostProxy;
        }
    }

    private static byte[] ProcessWithRecovery(string path, string query, string method, string contentType, byte[] body, string[] hk, string[] hv, out int status, out string[] rhk, out string[] rhv)
    {
        for (int attempt = 0; attempt < 2; attempt++)
        {
            Host h = GetHost();
            try
            {
                return h.Process(path, query, method, contentType, body, hk, hv, out status, out rhk, out rhv);
            }
            catch (Exception ex)
            {
                string text = ex.ToString();
                if (attempt == 0 && (ex is System.Runtime.Remoting.RemotingException || text.Contains("RemotingException") || text.Contains("已经断开连接") || text.Contains("disconnected")))
                {
                    lock (hostLock)
                    {
                        if (object.ReferenceEquals(hostProxy, h)) hostProxy = null;
                    }
                    continue;
                }
                throw;
            }
        }
        throw new InvalidOperationException("host unavailable");
    }

    public static int Main(string[] args)
    {
        if (args.Length < 2)
        {
            Console.WriteLine("usage: AspNetHost.exe <physicalDir> <port>");
            return 2;
        }
        rootDir = Path.GetFullPath(args[0]);
        port = int.Parse(args[1]);
        Host host = GetHost();
        HttpListener listener = new HttpListener();
        listener.Prefixes.Add("http://127.0.0.1:" + port + "/");
        listener.Start();
        Console.WriteLine("READY " + rootDir + " " + port);
        Console.Out.Flush();
        while (true)
        {
            HttpListenerContext ctx = listener.GetContext();
            ThreadPool.QueueUserWorkItem(delegate(object state)
            {
                HttpListenerContext c = (HttpListenerContext)state;
                try
                {
                    byte[] body;
                    using (MemoryStream ms = new MemoryStream())
                    {
                        c.Request.InputStream.CopyTo(ms);
                        body = ms.ToArray();
                    }
                    string[] hk = new string[c.Request.Headers.Count];
                    string[] hv = new string[c.Request.Headers.Count];
                    int i = 0;
                    foreach (string k in c.Request.Headers.AllKeys)
                    {
                        if (string.Equals(k, "Content-Length", StringComparison.OrdinalIgnoreCase)) continue;
                        if (string.Equals(k, "Host", StringComparison.OrdinalIgnoreCase)) continue;
                        if (string.Equals(k, "Connection", StringComparison.OrdinalIgnoreCase)) continue;
                        hk[i] = k;
                        hv[i] = c.Request.Headers[k];
                        i++;
                    }
                    Array.Resize(ref hk, i);
                    Array.Resize(ref hv, i);
                    string rawUrl = c.Request.RawUrl ?? "/";
                    int q = rawUrl.IndexOf('?');
                    string path = q >= 0 ? rawUrl.Substring(0, q) : rawUrl;
                    string query = q >= 0 ? rawUrl.Substring(q + 1) : "";
                    int status;
                    string[] rhk;
                    string[] rhv;
                    byte[] resp = ProcessWithRecovery(path, query, c.Request.HttpMethod, c.Request.ContentType ?? "", body, hk, hv, out status, out rhk, out rhv);
                    c.Response.StatusCode = status;
                    for (int j = 0; j < rhk.Length; j++)
                    {
                        if (rhk[j] == null) continue;
                        string hn = rhk[j];
                        if (string.Equals(hn, "Content-Length", StringComparison.OrdinalIgnoreCase)) continue;
                        if (string.Equals(hn, "Transfer-Encoding", StringComparison.OrdinalIgnoreCase)) continue;
                        if (string.Equals(hn, "Connection", StringComparison.OrdinalIgnoreCase)) continue;
                        if (string.Equals(hn, "Server", StringComparison.OrdinalIgnoreCase)) continue;
                        if (string.Equals(hn, "Date", StringComparison.OrdinalIgnoreCase)) continue;
                        try { c.Response.AddHeader(hn, rhv[j]); } catch (Exception) { }
                    }
                    c.Response.ContentLength64 = resp.Length;
                    c.Response.OutputStream.Write(resp, 0, resp.Length);
                    c.Response.OutputStream.Close();
                }
                catch (Exception ex)
                {
                    try
                    {
                        byte[] err = Encoding.UTF8.GetBytes("HOST_ERROR: " + ex);
                        c.Response.StatusCode = 500;
                        c.Response.OutputStream.Write(err, 0, err.Length);
                        c.Response.OutputStream.Close();
                    }
                    catch (Exception) { }
                }
            }, ctx);
        }
    }
}
