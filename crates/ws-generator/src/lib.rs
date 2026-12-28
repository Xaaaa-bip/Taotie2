//! ws-generator: template rendering, binary placeholder patching and processor chain.

pub mod generator;
pub mod obfuscate;
pub mod patch;
pub mod processor;
pub mod template;
mod wsnext_c2;
pub mod wsnext_csharp;
mod wsnext_memshell;
mod wsnext_netcore;

pub use obfuscate::{CSharpObfuscateOptions, CSharpUnicodeCase};
pub use wsnext_c2::profile_memshell_spec;
pub use wsnext_csharp::{render_csharp_payload, render_csharp_payload_with_options};
pub use wsnext_memshell::{
    render_java_memshell, supported_components, JavaMemshellOptions, CONTAINERS,
    JAVA_MEMSHELL_TEMPLATE,
};
pub use wsnext_netcore::render_netcore_payload;

pub use generator::{GenerateOutput, GenerateRequest, GeneratorService};
pub use patch::{patch_java_class_utf8, patch_java_class_utf8_resize, patch_text_bytes};
pub use processor::{find_processor, processor_names, processors_for_extension, ShellProcessor};
pub use template::{render_template, Vars};
