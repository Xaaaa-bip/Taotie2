using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Net;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Data;
using System.Data.Common;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO.Compression;
using System.Net.Sockets;
using System.Security.Principal;
using System.CodeDom.Compiler;
using System.Security.Cryptography;
using System.Text.RegularExpressions;
using System.Web;
using System.Web.Hosting;
using System.Web.Caching;
using System.Xml;
using Microsoft.CSharp;
using Microsoft.Win32;

namespace Kx7Qm
{
    public sealed class PortScanModule
    {
        public object info(IDictionary<string, object> args)
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            o["success"] = true;
            o["module"] = "portscan";
            o["typeName"] = "PortScanModule";
            o["supports"] = new string[] { "info", "scan", "portscan" };
            o["args"] = new string[] { "host/hosts", "ports", "timeoutMs", "threads", "banner" };
            return o;
        }

        public object scan(IDictionary<string, object> args)
        {
            try
            {
                List<string> hosts = ParseHosts(args);
                List<int> ports = ParsePorts(args);
                if (hosts.Count == 0) throw new ArgumentException("host/hosts is required");
                if (ports.Count == 0) throw new ArgumentException("ports is required");
                int timeoutMs = (int)Util2.Long(args, new string[] { "timeoutMs" }, 500);
                if (timeoutMs < 50) timeoutMs = 50;
                if (timeoutMs > 10000) timeoutMs = 10000;
                int threads = (int)Util2.Long(args, new string[] { "threads" }, 64);
                if (threads < 1) threads = 1;
                if (threads > 256) threads = 256;
                bool banner = Util2.Bool(args, new string[] { "banner" }, false);
                int total = hosts.Count * ports.Count;
                if (total > 65536) throw new ArgumentException("scan too large (max 65536 probes)");

                List<object> results = new List<object>();
                object gate = new object();
                int next = 0;
                int nthreads = Math.Min(threads, total);
                Thread[] workers = new Thread[nthreads];
                for (int i = 0; i < nthreads; i++)
                {
                    workers[i] = new Thread(delegate()
                    {
                        while (true)
                        {
                            int idx;
                            lock (gate)
                            {
                                if (next >= total) return;
                                idx = next;
                                next++;
                            }
                            string host = hosts[idx / ports.Count];
                            int port = ports[idx % ports.Count];
                            Dictionary<string, object> r = Probe(host, port, timeoutMs, banner);
                            if (r != null) lock (gate) { results.Add(r); }
                        }
                    });
                    workers[i].IsBackground = true;
                    workers[i].Start();
                }
                for (int i = 0; i < nthreads; i++) workers[i].Join();
                Dictionary<string, object> o = new Dictionary<string, object>();
                o["success"] = true;
                o["hosts"] = hosts;
                o["portCount"] = ports.Count;
                o["probes"] = total;
                o["openCount"] = results.Count;
                o["results"] = results;
                return o;
            }
            catch (Exception ex)
            {
                return Util2.Err(ex.Message);
            }
        }

        public object portscan(IDictionary<string, object> args) { return scan(args); }
        public object run(IDictionary<string, object> args) { return scan(args); }

        private static Dictionary<string, object> Probe(string host, int port, int timeoutMs, bool banner)
        {
            TcpClient c = new TcpClient();
            try
            {
                long t0 = Environment.TickCount;
                IAsyncResult ar = c.BeginConnect(host, port, null, null);
                if (!ar.AsyncWaitHandle.WaitOne(timeoutMs, false)) return null;
                c.EndConnect(ar);
                long latency = Environment.TickCount - t0;
                Dictionary<string, object> r = new Dictionary<string, object>();
                r["host"] = host;
                r["port"] = port;
                r["latencyMs"] = latency;
                if (banner)
                {
                    try
                    {
                        c.ReceiveTimeout = Math.Min(300, timeoutMs);
                        byte[] buf = new byte[256];
                        int n = c.GetStream().Read(buf, 0, buf.Length);
                        if (n > 0) r["banner"] = Encoding.GetEncoding("ISO-8859-1").GetString(buf, 0, n);
                    }
                    catch (Exception) { }
                }
                return r;
            }
            catch (Exception)
            {
                return null;
            }
            finally
            {
                try { c.Close(); } catch (Exception) { }
            }
        }

        private static void AddHosts(List<string> hosts, object v)
        {
            if (v == null) return;
            List<object> list = v as List<object>;
            if (list != null)
            {
                for (int i = 0; i < list.Count; i++) AddHostsText(hosts, Convert.ToString(list[i]));
                return;
            }
            AddHostsText(hosts, Convert.ToString(v));
        }

        private static void AddHostsText(List<string> hosts, string text)
        {
            if (text == null) return;
            string[] parts = text.Split(new char[] { ',', ';', ' ', '\t', '\r', '\n' }, StringSplitOptions.RemoveEmptyEntries);
            for (int i = 0; i < parts.Length; i++)
            {
                string p = parts[i].Trim();
                if (p.Length > 0 && !hosts.Contains(p)) hosts.Add(p);
            }
        }

        private static List<string> ParseHosts(IDictionary<string, object> args)
        {
            List<string> hosts = new List<string>();
            object v;
            if (args != null && args.TryGetValue("hosts", out v)) AddHosts(hosts, v);
            if (args != null && args.TryGetValue("host", out v)) AddHosts(hosts, v);
            return hosts;
        }

        private static void ParsePortSpec(List<int> ports, string spec)
        {
            string[] segs = spec.Split(new char[] { ',', ';', ' ', '\t', '\r', '\n' }, StringSplitOptions.RemoveEmptyEntries);
            for (int i = 0; i < segs.Length; i++)
            {
                string seg = segs[i].Trim();
                if (seg.Length == 0) continue;
                int dash = seg.IndexOf('-');
                if (dash > 0)
                {
                    int a, b;
                    if (int.TryParse(seg.Substring(0, dash).Trim(), out a) && int.TryParse(seg.Substring(dash + 1).Trim(), out b))
                    {
                        if (a > b) { int t = a; a = b; b = t; }
                        for (int p = a; p <= b && p <= 65535; p++) if (p >= 1 && !ports.Contains(p)) ports.Add(p);
                    }
                }
                else
                {
                    int p;
                    if (int.TryParse(seg, out p) && p >= 1 && p <= 65535 && !ports.Contains(p)) ports.Add(p);
                }
            }
        }

        private static List<int> ParsePorts(IDictionary<string, object> args)
        {
            List<int> ports = new List<int>();
            object v;
            if (args == null || !args.TryGetValue("ports", out v) || v == null) return ports;
            List<object> list = v as List<object>;
            if (list != null)
            {
                for (int i = 0; i < list.Count; i++)
                {
                    object o = list[i];
                    if (o == null) continue;
                    if (o is long || o is int || o is double || o is decimal)
                    {
                        int p = Convert.ToInt32(o);
                        if (p >= 1 && p <= 65535 && !ports.Contains(p)) ports.Add(p);
                    }
                    else ParsePortSpec(ports, Convert.ToString(o));
                }
                return ports;
            }
            ParsePortSpec(ports, Convert.ToString(v));
            return ports;
        }
    }

    public static class ExtEntry
    {
        public static void Register()
        {
            Runtime.RegisterModule("portscan", new PortScanModule());
        }
    }
}
