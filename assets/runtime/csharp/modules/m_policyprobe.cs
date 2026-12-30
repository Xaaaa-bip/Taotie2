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
    public sealed class PolicyProbeModule
    {
        public object info(IDictionary<string, object> args)
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            o["success"] = true;
            o["module"] = "policyprobe";
            o["typeName"] = "PolicyProbeModule";
            o["methods"] = new string[] { "info", "probe", "run", "execute" };
            o["description"] = "Read AppLocker/SRP/WDAC registry policy and test candidate executables";
            return o;
        }

        public object probe(IDictionary<string, object> args)
        {
            return RunProbe();
        }

        public object run(IDictionary<string, object> args) { return RunProbe(); }
        public object execute(IDictionary<string, object> args) { return RunProbe(); }

        private static object RunProbe()
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            try
            {
                string report = global::PolicyProbe.Run.Report();
                o["success"] = true;
                o["module"] = "policyprobe";
                o["report"] = report;
                o["output"] = report;
                return o;
            }
            catch (Exception ex)
            {
                return PostEx3Util.Error("POLICYPROBE_ERROR", PostEx3Util.RootMessage(ex));
            }
        }
    }

    public static class ExtEntry
    {
        public static void Register()
        {
            Runtime.RegisterModule("policyprobe", new PolicyProbeModule());
        }
    }
}
