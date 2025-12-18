// DEX Module
// 包含高性能 CLOB 实现和主 DEX 引擎

// 高性能 CLOB 子模块（可选使用）
pub mod clob;

// 主 DEX 引擎实现
mod legacy;
pub use legacy::DexEngine;
