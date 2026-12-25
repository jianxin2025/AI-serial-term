//! ast-gui 的可复用部分。二进制 `ast`（src/main.rs）使用这里的模块，
//! 集成测试（tests/）也通过本库访问，避免 GUI 逻辑只能被二进制私有使用。

pub mod ansi;
