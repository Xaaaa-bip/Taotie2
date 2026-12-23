//! Language-specific code obfuscation passes applied during template generation.

pub mod java;

pub use java::obfuscate_java;
