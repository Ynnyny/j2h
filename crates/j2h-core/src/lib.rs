//! Java2Horizon core: the analysis half of the transpiler.
//!
//! - [`archive`]: opening a mod archive under size and path ceilings.
//! - [`metadata`]: loader metadata (Fabric, Quilt, NeoForge, Forge).
//! - [`classfile`]: the JVM class file format.
//! - [`stackty`]: the operand stack of a method, abstractly interpreted.
//! - [`analysis`]: what a mod's bytecode does, by rule.
//! - [`intake`]: one pass over a jar into metadata, classes and resources.
//! - [`ir`]: `JavaHorizonIR`, the versioned description of a mod.
//! - [`features`]: building the IR from intake and analysis.
//! - [`hooks`]: the official Horizon hook catalog, as far as it maps to Java.
//! - [`loader_events`]: hand-written mappings for the Fabric and Quilt callbacks
//!   the catalog does not declare.
//! - [`carry`]: checking the porter's result against the IR.

pub mod analysis;
pub mod archive;
pub mod carry;
pub mod classfile;
pub mod features;
pub mod hooks;
pub mod loader_events;
pub mod intake;
pub mod ir;
pub mod metadata;
pub mod stackty;
