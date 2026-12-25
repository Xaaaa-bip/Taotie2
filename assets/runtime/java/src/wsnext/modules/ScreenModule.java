package zq7kx.modules;

import java.awt.GraphicsEnvironment;
import java.awt.Image;
import java.awt.Rectangle;
import java.awt.Robot;
import java.awt.Toolkit;
import java.awt.image.BufferedImage;
import java.io.ByteArrayOutputStream;
import java.util.LinkedHashMap;
import java.util.Map;
import javax.imageio.ImageIO;

/** ws-next runtime module: target desktop screenshot (PNG) via java.awt.Robot. */
public class ScreenModule {

    public Object info(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        out.put("success", Boolean.TRUE);
        out.put("module", "screen");
        out.put("typeName", "ScreenModule");
        boolean headless = GraphicsEnvironment.isHeadless();
        out.put("headless", Boolean.valueOf(headless));
        out.put("supported", Boolean.valueOf(!headless));
        out.put("supports", new String[] {"info", "capture", "screenshot"});
        if (headless) {
            out.put("reason", "JVM is running headless (no desktop session available)");
        }
        return out;
    }

    public Object capture(Map args) {
        Map<String, Object> out = new LinkedHashMap<String, Object>();
        try {
            if (GraphicsEnvironment.isHeadless()) {
                throw new IllegalStateException("headless JVM: screenshot is not available");
            }
            Toolkit toolkit = Toolkit.getDefaultToolkit();
            java.awt.Dimension screen = toolkit.getScreenSize();
            Robot robot = new Robot();
            BufferedImage img = robot.createScreenCapture(new Rectangle(0, 0, screen.width, screen.height));
            ByteArrayOutputStream bos = new ByteArrayOutputStream();
            ImageIO.write(img, "png", bos);
            byte[] png = bos.toByteArray();
            out.put("success", Boolean.TRUE);
            out.put("format", "png");
            out.put("width", Integer.valueOf(screen.width));
            out.put("height", Integer.valueOf(screen.height));
            out.put("size", Integer.valueOf(png.length));
            out.put("imageBase64", zq7kx.Wb64.encodeToString(png));
        } catch (Throwable t) {
            out.put("success", Boolean.FALSE);
            out.put("error", String.valueOf(t.getMessage()));
        }
        return out;
    }

    public Object screenshot(Map args) {
        return capture(args);
    }

    public Object run(Map args) {
        return capture(args);
    }
}
