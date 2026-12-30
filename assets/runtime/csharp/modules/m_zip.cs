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
    public sealed class ZipModule
    {
        private static readonly uint[] CRC_TABLE = MakeCrcTable();
        private static uint[] MakeCrcTable()
        {
            uint[] t = new uint[256];
            for (uint n = 0; n < 256; n++)
            {
                uint c = n;
                for (int k = 0; k < 8; k++) c = ((c & 1) != 0) ? (0xEDB88320u ^ (c >> 1)) : (c >> 1);
                t[n] = c;
            }
            return t;
        }
        private static uint Crc32(byte[] d, int off, int len)
        {
            uint c = 0xFFFFFFFFu;
            for (int i = 0; i < len; i++) c = CRC_TABLE[(c ^ d[off + i]) & 0xFF] ^ (c >> 8);
            return c ^ 0xFFFFFFFFu;
        }
        private static ushort U16(byte[] b, int o) { return (ushort)(b[o] | (b[o + 1] << 8)); }
        private static uint U32(byte[] b, int o) { return (uint)(b[o] | (b[o + 1] << 8) | (b[o + 2] << 16) | (b[o + 3] << 24)); }
        private static void W16(Stream s, int v) { s.WriteByte((byte)(v & 0xFF)); s.WriteByte((byte)((v >> 8) & 0xFF)); }
        private static void W32(Stream s, uint v) { W16(s, (int)(v & 0xFFFF)); W16(s, (int)((v >> 16) & 0xFFFF)); }

        public object list(IDictionary<string, object> args)
        {
            string path = Util2.Str(args, new string[] { "path", "archivePath", "archive" }, "");
            try
            {
                byte[] z = File.ReadAllBytes(path);
                List<object> entries = new List<object>();
                int eocd = -1;
                for (int i = z.Length - 22; i >= Math.Max(0, z.Length - 65557); i--)
                {
                    if (U32(z, i) == 0x06054b50u) { eocd = i; break; }
                }
                if (eocd < 0) return Util2.Err("not a zip archive");
                int count = U16(z, eocd + 10);
                int cd = (int)U32(z, eocd + 16);
                int p = cd;
                for (int n = 0; n < count && p + 46 <= z.Length && U32(z, p) == 0x02014b50u; n++)
                {
                    int method = U16(z, p + 10);
                    uint csize = U32(z, p + 20);
                    uint usize = U32(z, p + 24);
                    int nl = U16(z, p + 28);
                    int xl = U16(z, p + 30);
                    int cl = U16(z, p + 32);
                    string name = Encoding.UTF8.GetString(z, p + 46, nl);
                    Dictionary<string, object> m = new Dictionary<string, object>();
                    m["name"] = name;
                    m["size"] = (long)usize;
                    m["compressed"] = (long)csize;
                    m["method"] = method;
                    entries.Add(m);
                    p += 46 + nl + xl + cl;
                }
                Dictionary<string, object> o = new Dictionary<string, object>();
                o["success"] = true;
                o["archive"] = path;
                o["entries"] = entries;
                return o;
            }
            catch (Exception ex)
            {
                return Util2.Err(ex.Message);
            }
        }

        private sealed class ZipRec
        {
            public string Name;
            public int Method;
            public uint Crc;
            public uint CSize;
            public uint USize;
            public uint Offset;
        }

        private static byte[] DeflateRaw(byte[] data)
        {
            MemoryStream ms = new MemoryStream();
            DeflateStream ds = new DeflateStream(ms, CompressionMode.Compress, true);
            ds.Write(data, 0, data.Length);
            ds.Close();
            return ms.ToArray();
        }

        private static byte[] InflateRaw(byte[] data, int off, int len)
        {
            MemoryStream ms = new MemoryStream(data, off, len);
            DeflateStream ds = new DeflateStream(ms, CompressionMode.Decompress);
            MemoryStream o = new MemoryStream();
            byte[] buf = new byte[8192];
            int n;
            while ((n = ds.Read(buf, 0, buf.Length)) > 0) o.Write(buf, 0, n);
            ds.Close();
            return o.ToArray();
        }

        public object compress(IDictionary<string, object> args)
        {
            string source = Util2.Str(args, new string[] { "sourcePath", "source", "path" }, "");
            string archive = Util2.Str(args, new string[] { "archivePath", "archive", "dest" }, "");
            if (source.Length == 0 || archive.Length == 0) return Util2.Err("sourcePath and archivePath are required");
            try
            {
                List<KeyValuePair<string, string>> files = new List<KeyValuePair<string, string>>();
                if (Directory.Exists(source))
                {
                    string baseName = Path.GetFileName(source.TrimEnd('\\', '/'));
                    AddDir(files, source, baseName + "/");
                }
                else if (File.Exists(source))
                {
                    files.Add(new KeyValuePair<string, string>(Path.GetFileName(source), source));
                }
                else
                {
                    return Util2.Err("source not found: " + source);
                }
                string parent = Path.GetDirectoryName(Path.GetFullPath(archive));
                if (!string.IsNullOrEmpty(parent) && !Directory.Exists(parent)) Directory.CreateDirectory(parent);
                MemoryStream outMs = new MemoryStream();
                List<ZipRec> recs = new List<ZipRec>();
                for (int i = 0; i < files.Count; i++)
                {
                    byte[] data = File.ReadAllBytes(files[i].Value);
                    byte[] comp = DeflateRaw(data);
                    int method = comp.Length < data.Length ? 8 : 0;
                    byte[] body = method == 8 ? comp : data;
                    ZipRec r = new ZipRec();
                    r.Name = files[i].Key;
                    r.Method = method;
                    r.Crc = Crc32(data, 0, data.Length);
                    r.CSize = (uint)body.Length;
                    r.USize = (uint)data.Length;
                    r.Offset = (uint)outMs.Position;
                    byte[] nameBytes = Encoding.UTF8.GetBytes(r.Name);
                    W32(outMs, 0x04034b50u);
                    W16(outMs, 20);
                    W16(outMs, 0x0800);
                    W16(outMs, method);
                    W16(outMs, 0);
                    W16(outMs, 0);
                    W32(outMs, r.Crc);
                    W32(outMs, r.CSize);
                    W32(outMs, r.USize);
                    W16(outMs, nameBytes.Length);
                    W16(outMs, 0);
                    outMs.Write(nameBytes, 0, nameBytes.Length);
                    outMs.Write(body, 0, body.Length);
                    recs.Add(r);
                }
                uint cdOffset = (uint)outMs.Position;
                for (int i = 0; i < recs.Count; i++)
                {
                    ZipRec r = recs[i];
                    byte[] nameBytes = Encoding.UTF8.GetBytes(r.Name);
                    W32(outMs, 0x02014b50u);
                    W16(outMs, 20);
                    W16(outMs, 20);
                    W16(outMs, 0x0800);
                    W16(outMs, r.Method);
                    W16(outMs, 0);
                    W16(outMs, 0);
                    W32(outMs, r.Crc);
                    W32(outMs, r.CSize);
                    W32(outMs, r.USize);
                    W16(outMs, nameBytes.Length);
                    W16(outMs, 0);
                    W16(outMs, 0);
                    W16(outMs, 0);
                    W16(outMs, 0);
                    W32(outMs, 0);
                    W32(outMs, r.Offset);
                    outMs.Write(nameBytes, 0, nameBytes.Length);
                }
                uint cdSize = (uint)outMs.Position - cdOffset;
                W32(outMs, 0x06054b50u);
                W16(outMs, 0);
                W16(outMs, 0);
                W16(outMs, recs.Count);
                W16(outMs, recs.Count);
                W32(outMs, cdSize);
                W32(outMs, cdOffset);
                W16(outMs, 0);
                File.WriteAllBytes(archive, outMs.ToArray());
                Dictionary<string, object> o = new Dictionary<string, object>();
                o["success"] = true;
                o["archive"] = Path.GetFullPath(archive);
                o["entries"] = recs.Count;
                return o;
            }
            catch (Exception ex)
            {
                return Util2.Err(ex.Message);
            }
        }

        private static void AddDir(List<KeyValuePair<string, string>> files, string dir, string prefix)
        {
            string[] entries = Directory.GetFileSystemEntries(dir);
            for (int i = 0; i < entries.Length; i++)
            {
                string e = entries[i];
                if (Directory.Exists(e)) AddDir(files, e, prefix + Path.GetFileName(e) + "/");
                else files.Add(new KeyValuePair<string, string>(prefix + Path.GetFileName(e), e));
            }
        }

        public object extract(IDictionary<string, object> args)
        {
            string archive = Util2.Str(args, new string[] { "archivePath", "path", "archive" }, "");
            string dest = Util2.Str(args, new string[] { "destPath", "targetPath", "dest" }, "");
            if (archive.Length == 0 || dest.Length == 0) return Util2.Err("archivePath and destPath are required");
            try
            {
                byte[] z = File.ReadAllBytes(archive);
                if (!Directory.Exists(dest)) Directory.CreateDirectory(dest);
                string destFull = Path.GetFullPath(dest);
                int p = 0;
                int count = 0;
                while (p + 30 <= z.Length && U32(z, p) == 0x04034b50u)
                {
                    int method = U16(z, p + 8);
                    uint csize = U32(z, p + 18);
                    int nl = U16(z, p + 26);
                    int xl = U16(z, p + 28);
                    string name = Encoding.UTF8.GetString(z, p + 30, nl).Replace('\\', '/');
                    int dataStart = p + 30 + nl + xl;
                    if (name.EndsWith("/"))
                    {
                        string d = Path.GetFullPath(Path.Combine(destFull, name));
                        if (d.StartsWith(destFull, StringComparison.OrdinalIgnoreCase)) Directory.CreateDirectory(d);
                    }
                    else
                    {
                        byte[] data = method == 8 ? InflateRaw(z, dataStart, (int)csize) : Slice(z, dataStart, (int)csize);
                        string target = Path.GetFullPath(Path.Combine(destFull, name));
                        if (!target.StartsWith(destFull, StringComparison.OrdinalIgnoreCase)) return Util2.Err("unsafe zip entry: " + name);
                        string parent = Path.GetDirectoryName(target);
                        if (!string.IsNullOrEmpty(parent) && !Directory.Exists(parent)) Directory.CreateDirectory(parent);
                        File.WriteAllBytes(target, data);
                        count++;
                    }
                    p = dataStart + (int)csize;
                    if ((U16(z, p - 0) & 0) == 0) { }
                }
                Dictionary<string, object> o = new Dictionary<string, object>();
                o["success"] = true;
                o["archivePath"] = archive;
                o["destPath"] = Path.GetFullPath(dest);
                o["extracted"] = count;
                return o;
            }
            catch (Exception ex)
            {
                return Util2.Err(ex.Message);
            }
        }

        private static byte[] Slice(byte[] b, int off, int len)
        {
            byte[] o = new byte[len];
            Buffer.BlockCopy(b, off, o, 0, len);
            return o;
        }
    }

    public static class ExtEntry
    {
        public static void Register()
        {
            Runtime.RegisterModule("zip", new ZipModule());
        }
    }
}
