// 语音输入的实现拆到 `voice/` 目录：采集、切句、编码各一个文件。
// 外部照旧 `from "./lib/voice"` 引，不关心里面分了几块。
export * from "./voice/index";
