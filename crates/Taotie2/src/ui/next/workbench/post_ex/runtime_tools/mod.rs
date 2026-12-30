//! Runtime-specific post-exploitation tools: Java (screen/avscan/classloader),
//! JVM child-process manager and C# assembly/module tools (cpui port).

pub mod csharp;
pub mod java;
pub mod jvm_process;

pub use csharp::render_csharp;
pub use java::render_java;
pub use jvm_process::render_jvm_process;

#[cfg(test)]
mod tests {
    use super::java::ScreenShot;

    #[test]
    fn java_tool_modules_align_with_runtime_and_plugin() {
        for module in ["screen", "avscan", "classloader"] {
            assert!(
                ws_plugin::builtin::java::JAVA_MODULES.contains(&module),
                "dedicated Java tool '{module}' missing from ws-plugin JAVA_MODULES"
            );
            assert!(
                ws_runtime::runtime_module(module).is_some(),
                "dedicated Java tool '{module}' missing from ws-runtime"
            );
        }
    }

    #[test]
    fn class_name_parser_and_screenshot_decode_work() {
        use base64::Engine as _;
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/runtime/java/classes/zq7kx/modules/ClassLoaderModule.class");
        let bytes = std::fs::read(path).expect("read bundled class");
        assert_eq!(
            crate::ui::next::workbench::post_ex::class_name_from_class_bytes(&bytes).as_deref(),
            Some("zq7kx.modules.ClassLoaderModule")
        );
        assert!(
            crate::ui::next::workbench::post_ex::class_name_from_class_bytes(b"not a class")
                .is_none()
        );

        let img = image::RgbaImage::from_pixel(2, 3, image::Rgba([10, 20, 30, 255]));
        let mut buf = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut buf, image::ImageFormat::Png)
            .expect("encode png");
        let b64 = base64::engine::general_purpose::STANDARD.encode(buf.get_ref());
        let shot = ScreenShot::from_png_b64(&b64).expect("decode screenshot");
        assert_eq!((shot.width, shot.height), (2, 3));
        assert!(ScreenShot::from_png_b64("not-base64!").is_none());
    }
}
