// WsAsmHost.exe - tiny .NET assembly host embedded in the ws-next .NET runtime.
// Usage: WsAsmHost.exe <assemblyPath> [args...]
// Loads the assembly from disk bytes and invokes its entry point, passing the
// remaining command line arguments; stdout/stderr are inherited so the caller
// can capture them through a pipe.
using System;
using System.IO;
using System.Reflection;
using System.Text;

internal static class WsAsmHost
{
    private static int Main(string[] args)
    {
        try
        {
            Console.OutputEncoding = Encoding.UTF8;
        }
        catch (Exception)
        {
        }
        if (args == null || args.Length < 1)
        {
            Console.Error.WriteLine("usage: WsAsmHost <assemblyPath> [args...]");
            return 2;
        }
        string path = args[0];
        string[] asmArgs = new string[Math.Max(0, args.Length - 1)];
        for (int i = 1; i < args.Length; i++) asmArgs[i - 1] = args[i];
        try
        {
            byte[] bytes = File.ReadAllBytes(path);
            Assembly asm = Assembly.Load(bytes);
            MethodInfo ep = asm.EntryPoint;
            if (ep == null)
            {
                Console.Error.WriteLine("assembly has no entry point");
                return 3;
            }
            ParameterInfo[] ps = ep.GetParameters();
            object[] invokeArgs = null;
            if (ps.Length == 1 && ps[0].ParameterType == typeof(string[]))
            {
                invokeArgs = new object[] { asmArgs };
            }
            else if (ps.Length == 1)
            {
                invokeArgs = new object[] { string.Join(" ", asmArgs) };
            }
            object rv = ep.Invoke(null, invokeArgs);
            if (rv is int)
            {
                return (int)rv;
            }
            return 0;
        }
        catch (TargetInvocationException tie)
        {
            Exception inner = tie.InnerException != null ? tie.InnerException : tie;
            Console.Error.WriteLine(inner.GetType().Name + ": " + inner.Message);
            return 1;
        }
        catch (Exception ex)
        {
            Console.Error.WriteLine(ex.GetType().Name + ": " + ex.Message);
            return 1;
        }
    }
}
