// ws-next SQL Server database-shell CLR loader.
// Loads the ws-next .NET Framework runtime + on-demand module assemblies that were
// registered in SQL Server by the client, then dispatches WSNP v1 JSON requests.
using System;
using System.Collections.Generic;
using System.Data.SqlTypes;
using System.Reflection;
using System.Text;
using Microsoft.SqlServer.Server;

public class WsDbClr
{
    private static MethodInfo _dispatch;
    private static MethodInfo _attach;
    private static readonly Dictionary<string, bool> Attached = new Dictionary<string, bool>(StringComparer.OrdinalIgnoreCase);

    private static Assembly LoadRelay(string simple)
    {
        string full = simple + ", Version=0.0.0.0, Culture=neutral, PublicKeyToken=null";
        try { return Assembly.Load(full); }
        catch (Exception) { return Assembly.Load(simple); }
    }

    private static void EnsureCore()
    {
        if (_dispatch != null) return;
        Assembly core = LoadRelay("relay_core");
        Type t = core.GetType("Kx7Qm.Runtime", true);
        _dispatch = t.GetMethod("Dispatch", BindingFlags.Public | BindingFlags.Static);
        _attach = t.GetMethod("Attach", BindingFlags.Public | BindingFlags.Static);
        if (_dispatch == null) throw new MissingMethodException("Kx7Qm.Runtime.Dispatch");
    }

    private static int ReadU32(byte[] data, int offset)
    {
        return (data[offset] << 24) | (data[offset + 1] << 16) | (data[offset + 2] << 8) | data[offset + 3];
    }

    private static byte[] Error(string message)
    {
        StringBuilder sb = new StringBuilder(message == null ? "" : message);
        sb.Replace("\\", "\\\\").Replace("\"", "\\\"").Replace("\r", "\r").Replace("\n", "\n");
        return Encoding.UTF8.GetBytes("{\"v\":1,\"id\":null,\"ok\":false,\"code\":\"INTERNAL\",\"err\":\"" + sb.ToString() + "\"}");
    }

    public static byte[] Execute(byte[] input)
    {
        try
        {
            if (input == null || input.Length < 12 || input[0] != (byte)'W' || input[1] != (byte)'D' || input[2] != (byte)'B' || input[3] != (byte)'1')
                return Error("invalid database shell frame");
            int count = ReadU32(input, 4);
            if (count < 0 || count > 64) return Error("invalid database shell frame count");
            int off = 8;
            List<string> names = new List<string>();
            for (int i = 0; i < count; i++)
            {
                if (off + 4 > input.Length) return Error("truncated database shell frame");
                int len = ReadU32(input, off); off += 4;
                if (len < 0 || len > 256 || off + len > input.Length) return Error("invalid database shell frame name");
                names.Add(Encoding.UTF8.GetString(input, off, len));
                off += len;
            }
            EnsureCore();
            for (int i = 0; i < names.Count; i++)
            {
                string name = names[i];
                if (string.IsNullOrEmpty(name) || Attached.ContainsKey(name)) continue;
                Assembly asm = LoadRelay(name);
                if (_attach != null) _attach.Invoke(null, new object[] { asm });
                Attached[name] = true;
            }
            int rest = input.Length - off;
            if (rest < 2) return Error("empty database shell request");
            byte[] json = new byte[rest];
            Buffer.BlockCopy(input, off, json, 0, rest);
            return (byte[])_dispatch.Invoke(null, new object[] { json });
        }
        catch (Exception e)
        {
            Exception cur = e;
            while (cur.InnerException != null) cur = cur.InnerException;
            return Error(cur.GetType().Name + ": " + cur.Message);
        }
    }

    [SqlFunction(DataAccess = DataAccessKind.None, SystemDataAccess = SystemDataAccessKind.None)]
    public static SqlBytes Call(SqlBytes input)
    {
        return new SqlBytes(Execute(input.IsNull ? null : input.Value));
    }
}
