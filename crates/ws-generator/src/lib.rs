//! ws-generator: template rendering, binary placeholder patching and processor chain.

pub mod generator;
pub mod obfuscate;
pub mod patch;
pub mod processor;
pub mod template;
mod wsnext_c2;

pub use generator::{GenerateOutput, GenerateRequest, GeneratorService};
pub use patch::{patch_java_class_utf8, patch_text_bytes};
pub use processor::{find_processor, processor_names, processors_for_extension, ShellProcessor};
pub use template::{render_template, Vars};
