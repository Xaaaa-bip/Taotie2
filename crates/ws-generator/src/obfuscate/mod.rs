//! Language-specific code obfuscation passes applied during template generation.

pub mod csharp;
pub mod java;

pub use csharp::{obfuscate_csharp, CSharpObfuscateOptions, CSharpUnicodeCase};
pub use java::obfuscate_java;
