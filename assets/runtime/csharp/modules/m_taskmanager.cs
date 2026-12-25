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
    public sealed class TaskManagerModule
    {
        private const uint TH32CS_SNAPPROCESS = 0x00000002;
        private const uint PROCESS_QUERY_LIMITED_INFORMATION = 0x1000;
        private const uint TOKEN_QUERY = 0x0008;
        private const int TokenUser = 1;

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        private struct PROCESSENTRY32W
        {
            public uint dwSize;
            public uint cntUsage;
            public uint th32ProcessID;
            public IntPtr th32DefaultHeapID;
            public uint th32ModuleID;
            public uint cntThreads;
            public uint th32ParentProcessID;
            public int pcPriClassBase;
            public uint dwFlags;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)]
            public string szExeFile;
        }

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern IntPtr CreateToolhelp32Snapshot(uint dwFlags, uint th32ProcessID);

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool Process32FirstW(IntPtr hSnapshot, ref PROCESSENTRY32W lppe);

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool Process32NextW(IntPtr hSnapshot, ref PROCESSENTRY32W lppe);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool CloseHandle(IntPtr hObject);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern IntPtr OpenProcess(uint dwDesiredAccess, bool bInheritHandle, uint dwProcessId);

        [DllImport("advapi32.dll", SetLastError = true)]
        private static extern bool OpenProcessToken(IntPtr ProcessHandle, uint DesiredAccess, out IntPtr TokenHandle);

        [DllImport("advapi32.dll", SetLastError = true)]
        private static extern bool GetTokenInformation(IntPtr TokenHandle, int TokenInformationClass, IntPtr TokenInformation, int TokenInformationLength, out int ReturnLength);

        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool LookupAccountSidW(string lpSystemName, IntPtr Sid, StringBuilder lpName, ref int cchName, StringBuilder lpReferencedDomainName, ref int cchReferencedDomainName, out int peUse);

        private static string ProcessOwner(uint pid)
        {
            if (pid == 4) return "NT AUTHORITY\\SYSTEM";
            IntPtr proc = IntPtr.Zero;
            IntPtr tok = IntPtr.Zero;
            IntPtr buf = IntPtr.Zero;
            try
            {
                proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid);
                if (proc == IntPtr.Zero) return "";
                if (!OpenProcessToken(proc, TOKEN_QUERY, out tok)) return "";
                int len = 0;
                GetTokenInformation(tok, TokenUser, IntPtr.Zero, 0, out len);
                if (len <= 0) return "";
                buf = Marshal.AllocHGlobal(len);
                if (!GetTokenInformation(tok, TokenUser, buf, len, out len)) return "";
                IntPtr sid = Marshal.ReadIntPtr(buf, 0);
                if (sid == IntPtr.Zero) return "";
                StringBuilder name = new StringBuilder(256);
                StringBuilder dom = new StringBuilder(256);
                int nl = name.Capacity;
                int dl = dom.Capacity;
                int use;
                if (!LookupAccountSidW(null, sid, name, ref nl, dom, ref dl, out use)) return "";
                string d = dom.ToString();
                string n = name.ToString();
                if (d.Length > 0) return d + "\\" + n;
                return n;
            }
            catch (Exception)
            {
                return "";
            }
            finally
            {
                if (buf != IntPtr.Zero) Marshal.FreeHGlobal(buf);
                if (tok != IntPtr.Zero) CloseHandle(tok);
                if (proc != IntPtr.Zero) CloseHandle(proc);
            }
        }

        private static Dictionary<int, long> SnapshotWorkingSets()
        {
            Dictionary<int, long> map = new Dictionary<int, long>();
            Process[] procs = Process.GetProcesses();
            for (int i = 0; i < procs.Length; i++)
            {
                try
                {
                    map[procs[i].Id] = procs[i].WorkingSet64;
                }
                catch (Exception)
                {
                }
                finally
                {
                    try { procs[i].Dispose(); } catch (Exception) { }
                }
            }
            return map;
        }

        private static List<object> ListNative()
        {
            List<object> list = new List<object>();
            IntPtr snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if (snap == IntPtr.Zero || snap == new IntPtr(-1)) return list;
            try
            {
                Dictionary<int, long> wsMap = SnapshotWorkingSets();
                PROCESSENTRY32W pe = new PROCESSENTRY32W();
                pe.dwSize = (uint)Marshal.SizeOf(typeof(PROCESSENTRY32W));
                if (Process32FirstW(snap, ref pe))
                {
                    do
                    {
                        Dictionary<string, object> m = new Dictionary<string, object>();
                        m["pid"] = pe.th32ProcessID.ToString();
                        m["ppid"] = pe.th32ParentProcessID.ToString();
                        m["name"] = pe.szExeFile ?? "";
                        m["user"] = ProcessOwner(pe.th32ProcessID);
                        long ws = 0;
                        if (!wsMap.TryGetValue((int)pe.th32ProcessID, out ws)) ws = 0;
                        m["workingSet"] = ws;
                        list.Add(m);
                    } while (Process32NextW(snap, ref pe));
                }
            }
            catch (Exception)
            {
            }
            finally
            {
                CloseHandle(snap);
            }
            return list;
        }

        public object list(IDictionary<string, object> args)
        {
            List<object> list = ListNative();
            if (list.Count == 0)
            {
                Process[] procs = Process.GetProcesses();
                for (int i = 0; i < procs.Length; i++)
                {
                    Process p = procs[i];
                    try
                    {
                        Dictionary<string, object> m = new Dictionary<string, object>();
                        m["pid"] = p.Id.ToString();
                        string name = p.ProcessName;
                        try
                        {
                            string file = p.MainModule.FileName;
                            name = Path.GetFileName(file);
                        }
                        catch (Exception)
                        {
                        }
                        m["ppid"] = "";
                        m["name"] = name;
                        m["user"] = ProcessOwner((uint)p.Id);
                        long ws = 0;
                        try { ws = p.WorkingSet64; } catch (Exception) { }
                        m["workingSet"] = ws;
                        list.Add(m);
                    }
                    catch (Exception)
                    {
                    }
                    finally
                    {
                        try { p.Dispose(); } catch (Exception) { }
                    }
                }
            }
            Dictionary<string, object> resp = new Dictionary<string, object>();
            resp["success"] = true;
            resp["processes"] = list;
            resp["list"] = list;
            return resp;
        }

        public object kill(IDictionary<string, object> args)
        {
            string pidStr = Util.StrArg(args, new string[] { "pid", "processId" }, "");
            Dictionary<string, object> resp = new Dictionary<string, object>();
            try
            {
                int pid = int.Parse(pidStr.Trim());
                Process p = Process.GetProcessById(pid);
                p.Kill();
                resp["success"] = true;
                resp["exitCode"] = 0;
                resp["output"] = "terminated pid " + pid;
            }
            catch (Exception ex)
            {
                resp["success"] = false;
                resp["exitCode"] = -1;
                resp["output"] = ex.Message;
            }
            return resp;
        }
    }

    public static class ExtEntry
    {
        public static void Register()
        {
            Runtime.RegisterModule("taskmanager", new TaskManagerModule());
        }
    }
}
