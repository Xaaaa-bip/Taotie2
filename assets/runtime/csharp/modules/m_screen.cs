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
    public sealed class ScreenModule
    {
        [DllImport("user32.dll")]
        private static extern int GetSystemMetrics(int nIndex);
        const int SM_CXSCREEN = 0;
        const int SM_CYSCREEN = 1;

        public object info(IDictionary<string, object> args)
        {
            Dictionary<string, object> o = new Dictionary<string, object>();
            o["success"] = true;
            o["module"] = "screen";
            o["typeName"] = "ScreenModule";
            o["headless"] = false;
            o["supported"] = true;
            o["supports"] = new string[] { "info", "capture", "screenshot" };
            return o;
        }

        public object capture(IDictionary<string, object> args)
        {
            try
            {
                int w = GetSystemMetrics(SM_CXSCREEN);
                int h = GetSystemMetrics(SM_CYSCREEN);
                if (w <= 0 || h <= 0) throw new InvalidOperationException("no interactive desktop (session 0)");
                using (Bitmap bmp = new Bitmap(w, h, PixelFormat.Format24bppRgb))
                {
                    using (Graphics g = Graphics.FromImage(bmp))
                    {
                        g.CopyFromScreen(0, 0, 0, 0, new Size(w, h), CopyPixelOperation.SourceCopy);
                    }
                    using (MemoryStream ms = new MemoryStream())
                    {
                        bmp.Save(ms, ImageFormat.Png);
                        byte[] png = ms.ToArray();
                        Dictionary<string, object> o = new Dictionary<string, object>();
                        o["success"] = true;
                        o["format"] = "png";
                        o["width"] = w;
                        o["height"] = h;
                        o["size"] = png.Length;
                        o["imageBase64"] = Wb64.Encode(png);
                        return o;
                    }
                }
            }
            catch (Exception ex)
            {
                return Util2.Err(ex.Message);
            }
        }

        public object screenshot(IDictionary<string, object> args) { return capture(args); }
        public object run(IDictionary<string, object> args) { return capture(args); }
    }

    public static class ExtEntry
    {
        public static void Register()
        {
            Runtime.RegisterModule("screen", new ScreenModule());
        }
    }
}
