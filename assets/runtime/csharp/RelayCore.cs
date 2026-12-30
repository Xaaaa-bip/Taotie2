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
    internal static class CoreTag
    {
        internal const string V = "q7L2xV9mN4kR8sT1";
        internal static string Value() { return "q7L2xV9mN4kR8sT1"; }
    }

    public static class Runtime
    {
        public const int PROTOCOL_VERSION = 1;

        private static readonly Dictionary<string, object> MODULES = new Dictionary<string, object>();

        public interface ITokenHook
        {
            bool IsActive();
            bool Enter();
            void Leave();
        }

        public static ITokenHook TokenHook;

        static Runtime()
        {
            AppDomain.CurrentDomain.AssemblyResolve += new ResolveEventHandler(OnAssemblyResolve);
        }

        private static Assembly OnAssemblyResolve(object sender, ResolveEventArgs args)
        {
            try
            {
                string want = new AssemblyName(args.Name).Name;
                Assembly[] loaded = AppDomain.CurrentDomain.GetAssemblies();
                for (int i = 0; i < loaded.Length; i++)
                {
                    if (string.Equals(loaded[i].GetName().Name, want, StringComparison.OrdinalIgnoreCase))
                    {
                        return loaded[i];
                    }
                }
            }
            catch (Exception)
            {
            }
            return null;
        }

        private static string WireModuleId(string name)
        {
            uint h = 2166136261u;
            byte[] bytes = Encoding.UTF8.GetBytes(name ?? "");
            for (int i = 0; i < bytes.Length; i++)
            {
                h ^= bytes[i];
                h *= 16777619u;
            }
            h ^= h >> 16;
            return h.ToString("x8");
        }

        public static void RegisterModule(string name, object instance)
        {
            if (string.IsNullOrEmpty(name) || instance == null) return;
            lock (MODULES)
            {
                MODULES[WireModuleId(name)] = instance;
            }
        }

        /// <summary>Register modules from an on-demand extension assembly (Kx7Qm.ExtEntry.Register).</summary>
        public static void Attach(Assembly asm)
        {
            if (asm == null) return;
            try
            {
                Type entry = asm.GetType("Kx7Qm.ExtEntry", false);
                if (entry == null) return;
                MethodInfo reg = entry.GetMethod("Register", BindingFlags.Public | BindingFlags.Static);
                if (reg != null) reg.Invoke(null, null);
            }
            catch (Exception)
            {
            }
        }

        public static byte[] Dispatch(byte[] request)
        {
            object id = null;
            if (request == null || request.Length == 0)
            {
                return ErrorJson(null, "BAD_REQUEST", "empty request", null);
            }
            try
            {
                string text = Encoding.UTF8.GetString(request);
                object parsed = Json.Parse(text);
                IDictionary<string, object> req = parsed as IDictionary<string, object>;
                if (req == null)
                {
                    throw new ArgumentException("JSON object expected");
                }
                object idObj;
                if (req.TryGetValue("id", out idObj)) id = idObj;
                string op = Str(req, "op");
                if (op == "ping")
                {
                    return OkJson(id, Ping());
                }
                if (op == "call")
                {
                    return Call(id, req);
                }
                if (op == "asset")
                {
                    IDictionary<string, object> a = new Dictionary<string, object>();
                    a["name"] = Str(req, "name");
                    a["size"] = (long)0;
                    a["complete"] = true;
                    return OkJson(id, a);
                }
                Dictionary<string, object> extra = new Dictionary<string, object>();
                extra["op"] = op;
                return ErrorJson(id, "BAD_OP", "unknown op: " + op, extra);
            }
            catch (ArgumentException bad)
            {
                return ErrorJson(id, "BAD_REQUEST", Describe(bad), null);
            }
            catch (Exception ex)
            {
                return ErrorJson(id, "INTERNAL", Describe(ex), null);
            }
        }

        public static string Describe(Exception ex)
        {
            Exception cur = ex;
            while (cur.InnerException != null && cur.InnerException != cur)
            {
                cur = cur.InnerException;
            }
            return cur.GetType().Name + ": " + cur.Message;
        }

        private static Dictionary<string, object> Ping()
        {
            Dictionary<string, object> outMap = new Dictionary<string, object>();
            outMap["os"] = "Windows " + Environment.OSVersion.Version.ToString();
            outMap["arch"] = IntPtr.Size == 8 ? "amd64" : "x86";
            outMap["user"] = Environment.UserName;
            string host = "";
            try { host = Dns.GetHostName(); } catch (Exception) { }
            outMap["hostname"] = host;
            return outMap;
        }

        private static byte[] Call(object id, IDictionary<string, object> req)
        {
            string module = Str(req, "module");
            string method = Str(req, "method");
            if (method.Length == 0) method = "handle";
            IDictionary<string, object> args = new Dictionary<string, object>(StringComparer.OrdinalIgnoreCase);
            object rawArgs;
            if (req.TryGetValue("args", out rawArgs))
            {
                IDictionary<string, object> m = rawArgs as IDictionary<string, object>;
                if (m != null)
                {
                    foreach (KeyValuePair<string, object> kv in m) args[kv.Key] = kv.Value;
                }
            }
            if (module.Length == 0 || !MODULES.ContainsKey(module))
            {
                Dictionary<string, object> extra = new Dictionary<string, object>();
                extra["module"] = module;
                return ErrorJson(id, "MODULE_NOT_FOUND", "unknown module: " + module, extra);
            }
            object instance = MODULES[module];
            bool tokenEntered = false;
            ITokenHook hook = TokenHook;
            if (hook != null && hook.IsActive())
            {
                try { tokenEntered = hook.Enter(); }
                catch (Exception) { tokenEntered = false; }
            }
            try
            {
                object result = Invoke(instance, method, args);
                return OkJson(id, result);
            }
            catch (Exception ex)
            {
                return ErrorJson(id, "INTERNAL", Describe(ex), null);
            }
            finally
            {
                if (tokenEntered && hook != null) hook.Leave();
            }
        }

        private static object Invoke(object instance, string method, IDictionary<string, object> args)
        {
            Type type = instance.GetType();
            MethodInfo[] methods = type.GetMethods(BindingFlags.Public | BindingFlags.Instance);
            MethodInfo fallback = null;
            foreach (MethodInfo m in methods)
            {
                if (!string.Equals(m.Name, method, StringComparison.OrdinalIgnoreCase)) continue;
                ParameterInfo[] ps = m.GetParameters();
                if (ps.Length == 1 && ps[0].ParameterType.IsAssignableFrom(typeof(Dictionary<string, object>)))
                {
                    return m.Invoke(instance, new object[] { ToPlainDictionary(args) });
                }
                if (ps.Length == 1 && ps[0].ParameterType == typeof(IDictionary<string, object>))
                {
                    return m.Invoke(instance, new object[] { args });
                }
                if (ps.Length == 0)
                {
                    fallback = m;
                    continue;
                }
            }
            if (fallback != null) return fallback.Invoke(instance, new object[0]);
            throw new MissingMethodException(type.Name + "." + method + "(Map)");
        }

        private static Dictionary<string, object> ToPlainDictionary(IDictionary<string, object> src)
        {
            Dictionary<string, object> d = new Dictionary<string, object>(StringComparer.OrdinalIgnoreCase);
            foreach (KeyValuePair<string, object> kv in src) d[kv.Key] = kv.Value;
            return d;
        }

        internal static string Str(IDictionary<string, object> d, string key)
        {
            object v;
            if (d == null || !d.TryGetValue(key, out v) || v == null) return "";
            return v.ToString();
        }

        internal static byte[] OkJson(object id, object data)
        {
            Dictionary<string, object> outMap = new Dictionary<string, object>();
            outMap["v"] = PROTOCOL_VERSION;
            outMap["id"] = id;
            outMap["ok"] = true;
            outMap["data"] = data;
            return Encoding.UTF8.GetBytes(Json.Stringify(outMap));
        }

        internal static byte[] ErrorJson(object id, string code, string msg, Dictionary<string, object> extra)
        {
            Dictionary<string, object> outMap = new Dictionary<string, object>();
            outMap["v"] = PROTOCOL_VERSION;
            outMap["id"] = id;
            outMap["ok"] = false;
            outMap["code"] = code;
            outMap["err"] = msg;
            if (extra != null)
            {
                foreach (KeyValuePair<string, object> kv in extra) outMap[kv.Key] = kv.Value;
            }
            return Encoding.UTF8.GetBytes(Json.Stringify(outMap));
        }
    }

    public static class Wb64
    {
        public static string Encode(byte[] data)
        {
            return Convert.ToBase64String(data == null ? new byte[0] : data);
        }

        public static byte[] Decode(string s)
        {
            if (s == null) return new byte[0];
            StringBuilder clean = new StringBuilder(s.Length);
            for (int i = 0; i < s.Length; i++)
            {
                char c = s[i];
                if (c == ' ' || c == '\r' || c == '\n' || c == '\t') continue;
                if (c == '-') clean.Append('+');
                else if (c == '_') clean.Append('/');
                else clean.Append(c);
            }
            string t = clean.ToString().TrimEnd('=');
            int mod = t.Length % 4;
            if (mod == 2) t += "==";
            else if (mod == 3) t += "=";
            else if (mod == 1) t = t.Substring(0, t.Length - 1) + "==";
            return Convert.FromBase64String(t);
        }
    }

    public static class Json
    {
        public static object Parse(string text)
        {
            Parser p = new Parser(text);
            p.Ws();
            return p.Value();
        }

        public static string Stringify(object v)
        {
            StringBuilder sb = new StringBuilder();
            Write(sb, v);
            return sb.ToString();
        }

        private static void Write(StringBuilder sb, object v)
        {
            if (v == null)
            {
                sb.Append("null");
                return;
            }
            if (v is string)
            {
                Escape(sb, (string)v);
                return;
            }
            if (v is bool)
            {
                sb.Append(((bool)v) ? "true" : "false");
                return;
            }
            TypeCode tc = Type.GetTypeCode(v.GetType());
            if (tc == TypeCode.Byte || tc == TypeCode.SByte || tc == TypeCode.Int16 || tc == TypeCode.UInt16
                || tc == TypeCode.Int32 || tc == TypeCode.UInt32 || tc == TypeCode.Int64 || tc == TypeCode.UInt64
                || tc == TypeCode.Single || tc == TypeCode.Double || tc == TypeCode.Decimal)
            {
                sb.Append(Convert.ToString(v, System.Globalization.CultureInfo.InvariantCulture));
                return;
            }
            byte[] bytes = v as byte[];
            if (bytes != null)
            {
                Escape(sb, Convert.ToBase64String(bytes));
                return;
            }
            IDictionary dict = v as IDictionary;
            if (dict != null)
            {
                sb.Append('{');
                bool first = true;
                foreach (DictionaryEntry e in dict)
                {
                    if (!first) sb.Append(',');
                    first = false;
                    Escape(sb, Convert.ToString(e.Key) ?? "");
                    sb.Append(':');
                    Write(sb, e.Value);
                }
                sb.Append('}');
                return;
            }
            IEnumerable en = v as IEnumerable;
            if (en != null)
            {
                sb.Append('[');
                bool first = true;
                foreach (object item in en)
                {
                    if (!first) sb.Append(',');
                    first = false;
                    Write(sb, item);
                }
                sb.Append(']');
                return;
            }
            Escape(sb, Convert.ToString(v) ?? "");
        }

        private static void Escape(StringBuilder sb, string s)
        {
            sb.Append('"');
            for (int i = 0; i < s.Length; i++)
            {
                char c = s[i];
                switch (c)
                {
                    case '"': sb.Append("\\\""); break;
                    case '\\': sb.Append("\\\\"); break;
                    case '\n': sb.Append("\\n"); break;
                    case '\r': sb.Append("\\r"); break;
                    case '\t': sb.Append("\\t"); break;
                    case '\b': sb.Append("\\b"); break;
                    case '\f': sb.Append("\\f"); break;
                    default:
                        if (c < 0x20) sb.Append("\\u" + ((int)c).ToString("x4"));
                        else sb.Append(c);
                        break;
                }
            }
            sb.Append('"');
        }

        private sealed class Parser
        {
            private readonly string s;
            private int i;

            public Parser(string text)
            {
                s = text ?? "";
                i = 0;
            }

            public void Ws()
            {
                while (i < s.Length && char.IsWhiteSpace(s[i])) i++;
            }

            public object Value()
            {
                Ws();
                if (i >= s.Length) throw new ArgumentException("json");
                char c = s[i];
                if (c == '{') return Object();
                if (c == '[') return Array();
                if (c == '"') return String();
                if (string.CompareOrdinal(s, i, "true", 0, 4) == 0) { i += 4; return true; }
                if (string.CompareOrdinal(s, i, "false", 0, 5) == 0) { i += 5; return false; }
                if (string.CompareOrdinal(s, i, "null", 0, 4) == 0) { i += 4; return null; }
                return Number();
            }

            private Dictionary<string, object> Object()
            {
                Dictionary<string, object> d = new Dictionary<string, object>(StringComparer.OrdinalIgnoreCase);
                i++;
                Ws();
                if (i < s.Length && s[i] == '}') { i++; return d; }
                while (true)
                {
                    Ws();
                    string k = String();
                    Ws();
                    if (i >= s.Length || s[i] != ':') throw new ArgumentException("json");
                    i++;
                    d[k] = Value();
                    Ws();
                    if (i >= s.Length) throw new ArgumentException("json");
                    char c = s[i++];
                    if (c == '}') return d;
                    if (c != ',') throw new ArgumentException("json");
                }
            }

            private List<object> Array()
            {
                List<object> list = new List<object>();
                i++;
                Ws();
                if (i < s.Length && s[i] == ']') { i++; return list; }
                while (true)
                {
                    list.Add(Value());
                    Ws();
                    if (i >= s.Length) throw new ArgumentException("json");
                    char c = s[i++];
                    if (c == ']') return list;
                    if (c != ',') throw new ArgumentException("json");
                }
            }

            private string String()
            {
                if (i >= s.Length || s[i] != '"') throw new ArgumentException("json");
                i++;
                StringBuilder sb = new StringBuilder();
                while (i < s.Length)
                {
                    char c = s[i++];
                    if (c == '"') return sb.ToString();
                    if (c != '\\')
                    {
                        sb.Append(c);
                        continue;
                    }
                    if (i >= s.Length) throw new ArgumentException("json");
                    char e = s[i++];
                    switch (e)
                    {
                        case '"': sb.Append('"'); break;
                        case '\\': sb.Append('\\'); break;
                        case '/': sb.Append('/'); break;
                        case 'b': sb.Append('\b'); break;
                        case 'f': sb.Append('\f'); break;
                        case 'n': sb.Append('\n'); break;
                        case 'r': sb.Append('\r'); break;
                        case 't': sb.Append('\t'); break;
                        case 'u':
                            if (i + 4 > s.Length) throw new ArgumentException("json");
                            sb.Append((char)Convert.ToInt32(s.Substring(i, 4), 16));
                            i += 4;
                            break;
                        default: throw new ArgumentException("json");
                    }
                }
                throw new ArgumentException("json");
            }

            private object Number()
            {
                int start = i;
                while (i < s.Length)
                {
                    char c = s[i];
                    if ((c >= '0' && c <= '9') || c == '-' || c == '+' || c == '.' || c == 'e' || c == 'E') i++;
                    else break;
                }
                string t = s.Substring(start, i - start);
                if (t.Length == 0) throw new ArgumentException("json");
                long l;
                if (t.IndexOf('.') < 0 && t.IndexOf('e') < 0 && t.IndexOf('E') < 0
                    && long.TryParse(t, System.Globalization.NumberStyles.Integer, System.Globalization.CultureInfo.InvariantCulture, out l))
                {
                    return l;
                }
                return double.Parse(t, System.Globalization.CultureInfo.InvariantCulture);
            }
        }
    }

    public static class Util
    {
        public static string DecodeAuto(byte[] data)
        {
            if (data == null) return "";
            try
            {
                UTF8Encoding strict = new UTF8Encoding(false, true);
                string s = strict.GetString(data);
                if (s.Length > 0 && s[0] == '﻿') s = s.Substring(1);
                return s;
            }
            catch (Exception)
            {
            }
            try
            {
                return Encoding.GetEncoding(936).GetString(data);
            }
            catch (Exception)
            {
            }
            return Encoding.Default.GetString(data);
        }

        public static string Permission(FileSystemInfo info)
        {
            StringBuilder sb = new StringBuilder();
            try
            {
                FileAttributes a = info.Attributes;
                sb.Append('R');
                if ((a & FileAttributes.ReadOnly) == 0) sb.Append('W');
                if ((a & FileAttributes.Directory) != 0) sb.Append('X');
            }
            catch (Exception)
            {
            }
            return sb.Length == 0 ? "F" : sb.ToString();
        }

        public static string QuoteArg(string arg)
        {
            if (arg == null) return "\"\"";
            if (arg.Length > 0 && arg.IndexOfAny(new char[] { ' ', '\t', '"' }) < 0) return arg;
            StringBuilder sb = new StringBuilder();
            sb.Append('"');
            int bs = 0;
            for (int i = 0; i < arg.Length; i++)
            {
                char c = arg[i];
                if (c == '\\')
                {
                    bs++;
                }
                else if (c == '"')
                {
                    sb.Append('\\', bs * 2 + 1);
                    sb.Append('"');
                    bs = 0;
                }
                else
                {
                    if (bs > 0) { sb.Append('\\', bs); bs = 0; }
                    sb.Append(c);
                }
            }
            if (bs > 0) sb.Append('\\', bs * 2);
            sb.Append('"');
            return sb.ToString();
        }

        public static string JoinArgs(List<string> argv)
        {
            StringBuilder sb = new StringBuilder();
            for (int i = 0; i < argv.Count; i++)
            {
                if (i > 0) sb.Append(' ');
                sb.Append(QuoteArg(argv[i]));
            }
            return sb.ToString();
        }

        public static byte[] RunProcessCapture(List<string> argv, string workdir, int timeoutMs, out int exitCode)
        {
            exitCode = -1;
            ProcessStartInfo psi = new ProcessStartInfo();
            psi.FileName = argv[0];
            psi.Arguments = JoinArgs(argv.GetRange(1, argv.Count - 1));
            psi.UseShellExecute = false;
            psi.CreateNoWindow = true;
            psi.RedirectStandardOutput = true;
            psi.RedirectStandardError = true;
            psi.RedirectStandardInput = true;
            if (!string.IsNullOrEmpty(workdir) && Directory.Exists(workdir)) psi.WorkingDirectory = workdir;
            Process p = Process.Start(psi);
            MemoryStream ms = new MemoryStream();
            object gate = new object();
            Thread t1 = new Thread(delegate() { Pump(p.StandardOutput.BaseStream, ms, gate); });
            Thread t2 = new Thread(delegate() { Pump(p.StandardError.BaseStream, ms, gate); });
            t1.IsBackground = true;
            t2.IsBackground = true;
            t1.Start();
            t2.Start();
            try { p.StandardInput.Close(); } catch (Exception) { }
            bool exited = p.WaitForExit(timeoutMs > 0 ? timeoutMs : 120000);
            if (!exited)
            {
                try { p.Kill(); } catch (Exception) { }
                try { p.WaitForExit(3000); } catch (Exception) { }
            }
            t1.Join(3000);
            t2.Join(3000);
            try { exitCode = p.ExitCode; } catch (Exception) { exitCode = -1; }
            try { p.Dispose(); } catch (Exception) { }
            lock (gate)
            {
                return ms.ToArray();
            }
        }

        private static void Pump(Stream src, MemoryStream dst, object gate)
        {
            try
            {
                byte[] buf = new byte[4096];
                int n;
                while ((n = src.Read(buf, 0, buf.Length)) > 0)
                {
                    if (n > 0)
                    {
                        lock (gate) { dst.Write(buf, 0, n); }
                    }
                }
            }
            catch (Exception)
            {
            }
        }

        public static bool BoolArg(IDictionary<string, object> args, string[] keys, bool fallback)
        {
            foreach (string k in keys)
            {
                object v;
                if (!args.TryGetValue(k, out v) || v == null) continue;
                if (v is bool) return (bool)v;
                string t = v.ToString().Trim().ToLowerInvariant();
                if (t == "true" || t == "1" || t == "yes") return true;
                if (t == "false" || t == "0" || t == "no") return false;
            }
            return fallback;
        }

        public static long LongArg(IDictionary<string, object> args, string[] keys, long fallback)
        {
            foreach (string k in keys)
            {
                object v;
                if (!args.TryGetValue(k, out v) || v == null) continue;
                try { return Convert.ToInt64(v); } catch (Exception) { }
                long parsed;
                if (long.TryParse(v.ToString().Trim(), out parsed)) return parsed;
            }
            return fallback;
        }

        public static string StrArg(IDictionary<string, object> args, string[] keys, string fallback)
        {
            foreach (string k in keys)
            {
                object v;
                if (!args.TryGetValue(k, out v) || v == null) continue;
                string s = v.ToString();
                if (s.Length > 0) return s;
            }
            return fallback;
        }
    }

    public static class Util2
    {
        public static string Str(IDictionary<string, object> a, string[] keys, string def)
        {
            return Util.StrArg(a, keys, def);
        }

        public static long Long(IDictionary<string, object> a, string[] keys, long def)
        {
            return Util.LongArg(a, keys, def);
        }

        public static bool Bool(IDictionary<string, object> a, string[] keys, bool def)
        {
            return Util.BoolArg(a, keys, def);
        }

        public static Dictionary<string, object> Err(string message)
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            o["success"] = false;
            o["error"] = message;
            o["message"] = message;
            return o;
        }
    }

    public static class PostEx3Util
    {
        public static byte[] DecodeB64(IDictionary<string, object> args, string[] keys)
        {
            for (int i = 0; i < keys.Length; i++)
            {
                string s = Util.StrArg(args, new string[] { keys[i] }, "").Trim();
                if (s.Length == 0) continue;
                try { return Wb64.Decode(s); }
                catch (Exception) { }
            }
            return null;
        }

        public static Dictionary<string, object> Error(string code, string message)
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            Dictionary<string, object> e = new Dictionary<string, object>();
            e["code"] = code;
            e["message"] = message;
            o["success"] = false;
            o["error"] = e;
            o["message"] = message;
            return o;
        }

        public static string RootMessage(Exception e)
        {
            Exception cur = e;
            while (cur.InnerException != null && cur.InnerException != cur) cur = cur.InnerException;
            return cur.GetType().Name + ": " + cur.Message;
        }

        public static string Hex(byte[] b)
        {
            if (b == null) return "";
            StringBuilder sb = new StringBuilder(b.Length * 2);
            for (int i = 0; i < b.Length; i++) sb.Append(b[i].ToString("X2"));
            return sb.ToString();
        }

        public static string[] SplitArgs(string line)
        {
            List<string> list = new List<string>();
            if (line == null) return list.ToArray();
            StringBuilder cur = new StringBuilder();
            bool inQuote = false;
            for (int i = 0; i < line.Length; i++)
            {
                char c = line[i];
                if (c == '"') inQuote = !inQuote;
                else if (char.IsWhiteSpace(c) && !inQuote)
                {
                    if (cur.Length > 0) { list.Add(cur.ToString()); cur.Length = 0; }
                }
                else cur.Append(c);
            }
            if (cur.Length > 0) list.Add(cur.ToString());
            return list.ToArray();
        }

        public static byte[] Xor(byte[] data, byte[] key)
        {
            if (data == null || key == null || key.Length == 0) return data;
            byte[] r = new byte[data.Length];
            for (int i = 0; i < data.Length; i++) r[i] = (byte)(data[i] ^ key[i % key.Length]);
            return r;
        }
    }

}
