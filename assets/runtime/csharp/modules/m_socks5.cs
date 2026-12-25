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
    /// <summary>Target-side no-auth SOCKS5 (CONNECT) server for pivoting.</summary>
    public sealed class Socks5Module
    {
        private sealed class Server
        {
            public string Bind;
            public int Port;
            public TcpListener Listener;
            public volatile bool Running;
            public int Active;
            public readonly List<TcpClient> Clients = new List<TcpClient>();
            public Thread AcceptThread;
        }

        private static readonly Dictionary<int, Server> SERVERS = new Dictionary<int, Server>();
        private static readonly object Sync = new object();

        public object info(IDictionary<string, object> args)
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            o["success"] = true;
            o["module"] = "socks5";
            o["typeName"] = "Socks5Module";
            o["supports"] = new string[] { "info", "start", "stop", "status", "list" };
            o["auth"] = "no-auth";
            o["command"] = "CONNECT";
            return o;
        }

        public object start(IDictionary<string, object> args)
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            try
            {
                int port = (int)Util.LongArg(args, new string[] { "port", "listenPort" }, 0);
                if (port <= 0 || port > 65535) throw new ArgumentException("port is required (1..65535)");
                string bind = Util.StrArg(args, new string[] { "bind", "host", "listenAddress" }, "0.0.0.0");
                lock (Sync)
                {
                    if (SERVERS.ContainsKey(port)) throw new InvalidOperationException("socks5 already listening on port " + port);
                    Server srv = new Server();
                    srv.Bind = bind;
                    srv.Port = port;
                    srv.Listener = new TcpListener(IPAddress.Parse(bind), port);
                    srv.Listener.Start();
                    srv.Running = true;
                    Thread t = new Thread(delegate() { AcceptLoop(srv); });
                    t.IsBackground = true;
                    t.Start();
                    srv.AcceptThread = t;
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
                    o["error"] = "no socks5 server running" + (port > 0 ? " on port " + port : "");
                    return o;
                }
                Shutdown(srv);
                o["success"] = true;
                o["stoppedPort"] = port;
                return o;
            }
        }

        public object status(IDictionary<string, object> args)
        {
            return List();
        }

        public object list(IDictionary<string, object> args)
        {
            return List();
        }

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

        private static void Shutdown(Server srv)
        {
            srv.Running = false;
            try { srv.Listener.Stop(); } catch (Exception) { }
            lock (srv.Clients)
            {
                for (int i = 0; i < srv.Clients.Count; i++)
                {
                    try { srv.Clients[i].Close(); } catch (Exception) { }
                }
                srv.Clients.Clear();
            }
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
                Thread worker = new Thread(delegate() { HandleClient(srv, client); });
                worker.IsBackground = true;
                worker.Start();
            }
        }

        private static void HandleClient(Server srv, TcpClient client)
        {
            TcpClient target = null;
            try
            {
                NetworkStream cs = client.GetStream();
                byte[] head = ReadExact(cs, 2);
                if (head == null || head[0] != 0x05) return;
                int nmethods = head[1];
                byte[] methods = ReadExact(cs, nmethods);
                if (methods == null) return;
                cs.Write(new byte[] { 0x05, 0x00 }, 0, 2);
                cs.Flush();
                byte[] req = ReadExact(cs, 4);
                if (req == null || req[0] != 0x05) return;
                int cmd = req[1];
                int atyp = req[3];
                string host;
                if (atyp == 1)
                {
                    byte[] ip = ReadExact(cs, 4);
                    if (ip == null) return;
                    host = ip[0] + "." + ip[1] + "." + ip[2] + "." + ip[3];
                }
                else if (atyp == 3)
                {
                    byte[] l = ReadExact(cs, 1);
                    if (l == null) return;
                    byte[] name = ReadExact(cs, l[0]);
                    if (name == null) return;
                    host = Encoding.ASCII.GetString(name);
                }
                else if (atyp == 4)
                {
                    byte[] ip6 = ReadExact(cs, 16);
                    if (ip6 == null) return;
                    host = new IPAddress(ip6).ToString();
                }
                else return;
                byte[] pb = ReadExact(cs, 2);
                if (pb == null) return;
                int port = (pb[0] << 8) | pb[1];
                if (cmd != 1)
                {
                    cs.Write(new byte[] { 0x05, 0x07, 0x00, 0x01, 0, 0, 0, 0, 0, 0 }, 0, 10);
                    return;
                }
                target = new TcpClient();
                IAsyncResult ar = target.BeginConnect(host, port, null, null);
                if (!ar.AsyncWaitHandle.WaitOne(10000, false))
                {
                    cs.Write(new byte[] { 0x05, 0x04, 0x00, 0x01, 0, 0, 0, 0, 0, 0 }, 0, 10);
                    return;
                }
                target.EndConnect(ar);
                target.NoDelay = true;
                cs.Write(new byte[] { 0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0 }, 0, 10);
                cs.Flush();
                NetworkStream ts = target.GetStream();
                Thread up = new Thread(delegate()
                {
                    Copy(cs, ts);
                    try { target.Close(); } catch (Exception) { }
                });
                up.IsBackground = true;
                up.Start();
                Copy(ts, cs);
                try { client.Close(); } catch (Exception) { }
                up.Join(1000);
            }
            catch (Exception)
            {
            }
            finally
            {
                try { if (target != null) target.Close(); } catch (Exception) { }
                try { client.Close(); } catch (Exception) { }
                lock (srv.Clients) { srv.Clients.Remove(client); }
                Interlocked.Decrement(ref srv.Active);
            }
        }

        private static byte[] ReadExact(NetworkStream ns, int n)
        {
            if (n <= 0) return new byte[0];
            byte[] buf = new byte[n];
            int off = 0;
            while (off < n)
            {
                int r = ns.Read(buf, off, n - off);
                if (r <= 0) return null;
                off += r;
            }
            return buf;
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
            Runtime.RegisterModule("socks5", new Socks5Module());
        }
    }
}
