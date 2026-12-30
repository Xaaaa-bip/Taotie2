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
    public sealed class AvScanModule
    {
        private static readonly string[][] SIGNATURES = new string[][] {
            new string[]{"360tray.exe","360安全卫士-实时保护"}, new string[]{"360safe.exe","360安全卫士-主程序"},
            new string[]{"zhudongfangyu.exe","360安全卫士-主动防御"}, new string[]{"360sd.exe","360杀毒"},
            new string[]{"360skylarsvc","360终端安全管理系统"}, new string[]{"hipstray.exe","火绒安全-托盘"},
            new string[]{"hipsdaemon.exe","火绒安全-服务"}, new string[]{"wsctrl.exe","火绒安全-终端管控"},
            new string[]{"usysdiag.exe","火绒安全-驱动诊断"}, new string[]{"qqpctray.exe","腾讯电脑管家"},
            new string[]{"qqpcrtp.exe","腾讯电脑管家-实时防护"}, new string[]{"msmpeng.exe","Windows Defender"},
            new string[]{"mpcmdrun.exe","Windows Defender CLI"}, new string[]{"nissrv.exe","Windows Defender 网络检查"},
            new string[]{"mssense.exe","Microsoft Defender for Endpoint"}, new string[]{"securityhealthservice.exe","Windows 安全中心"},
            new string[]{"avp.exe","Kaspersky"}, new string[]{"avpui.exe","Kaspersky"}, new string[]{"ekrn.exe","ESET NOD32"},
            new string[]{"egui.exe","ESET NOD32"}, new string[]{"avastsvc.exe","Avast"}, new string[]{"avastui.exe","Avast"},
            new string[]{"avgsvc.exe","AVG"}, new string[]{"avgui.exe","AVG"}, new string[]{"vsserv.exe","Bitdefender"},
            new string[]{"bdagent.exe","Bitdefender"}, new string[]{"sophosfsx.exe","Sophos"}, new string[]{"savservice.exe","Sophos Endpoint"},
            new string[]{"ccsvchst.exe","Symantec Endpoint Protection"}, new string[]{"smcgui.exe","Symantec"},
            new string[]{"mfemms.exe","McAfee Endpoint"}, new string[]{"mcshield.exe","McAfee"}, new string[]{"mcafee","McAfee"},
            new string[]{"csfalconservice.exe","CrowdStrike Falcon"}, new string[]{"sentinelagent.exe","SentinelOne"},
            new string[]{"sentinelone.exe","SentinelOne"}, new string[]{"elastic-endpoint.exe","Elastic Endpoint"},
            new string[]{"elastic-agent.exe","Elastic Agent"}, new string[]{"xagt.exe","FireEye HX"}, new string[]{"cb.exe","Carbon Black"},
            new string[]{"cbsensor.exe","Carbon Black"}, new string[]{"edr_agent.exe","EDR Agent"}, new string[]{"edrguard.exe","EDR Guard"},
            new string[]{"edrmon.exe","EDR Monitor"}, new string[]{"sangfor_edr.exe","深信服 EDR"}, new string[]{"edr_svc.exe","深信服 EDR"},
            new string[]{"qianxin_edr.exe","奇安信天擎 EDR"}, new string[]{"tqclient.exe","奇安信天擎"},
            new string[]{"clamd","ClamAV"}, new string[]{"freshclam","ClamAV"}, new string[]{"wazuh-agentd","Wazuh Agent"},
            new string[]{"osqueryd","osquery"}, new string[]{"falcon-sensor","CrowdStrike Falcon"}
        };

        public object info(IDictionary<string, object> args)
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            o["success"] = true;
            o["module"] = "avscan";
            o["typeName"] = "AvScanModule";
            o["methods"] = new string[] { "info", "scan" };
            o["signatureCount"] = SIGNATURES.Length;
            o["os"] = Environment.OSVersion.VersionString;
            o["supported"] = true;
            o["note"] = "in-process .NET process signature scan";
            return o;
        }

        public object scan(IDictionary<string, object> args)
        {
            Process[] procs = Process.GetProcesses();
            List<object> detected = new List<object>();
            Dictionary<string, bool> seen = new Dictionary<string, bool>();
            for (int i = 0; i < procs.Length; i++)
            {
                Process p = procs[i];
                try
                {
                    string name = p.ProcessName;
                    try
                    {
                        string file = p.MainModule.FileName;
                        name = Path.GetFileName(file);
                    }
                    catch (Exception) { }
                    string lower = name.ToLowerInvariant();
                    for (int j = 0; j < SIGNATURES.Length; j++)
                    {
                        string sig = SIGNATURES[j][0];
                        if (lower == sig || lower.IndexOf(sig) >= 0)
                        {
                            string key = lower + ":" + p.Id;
                            if (!seen.ContainsKey(key) && (seen[key] = true))
                            {
                                Dictionary<string, object> item = new Dictionary<string, object>();
                                item["pid"] = p.Id.ToString();
                                item["process"] = name;
                                item["product"] = SIGNATURES[j][1];
                                item["match"] = sig;
                                detected.Add(item);
                            }
                            break;
                        }
                    }
                }
                catch (Exception) { }
                finally
                {
                    try { p.Dispose(); } catch (Exception) { }
                }
            }
            Dictionary<string, object> o = new Dictionary<string, object>();
            o["success"] = true;
            o["os"] = "windows";
            o["processesScanned"] = procs.Length;
            o["detected"] = detected;
            o["count"] = detected.Count;
            o["signatureCount"] = SIGNATURES.Length;
            o["summary"] = detected.Count == 0 ? "未识别到常见杀软/EDR 进程（仅基于进程名特征库）" : ("识别到 " + detected.Count + " 个安全软件进程");
            return o;
        }
    }

    public static class ExtEntry
    {
        public static void Register()
        {
            Runtime.RegisterModule("avscan", new AvScanModule());
        }
    }
}
