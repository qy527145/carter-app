import { invoke } from "@tauri-apps/api/core";

// ---------------------------------------------------------------------------
// 个人档案：按领域分目录的 Markdown 记忆
// ---------------------------------------------------------------------------

/** 领域目录里的一篇。镜像 `memory::Doc`。 */
export type MemoryDoc = {
  /** 文件名（不含目录）。 */
  file: string;
  /** 文章标题：正文第一个 `# `，没有就用文件名。 */
  title: string;
  /** 正文字数（不含标题行）。 */
  chars: number;
  /** 列表上的一行预览。 */
  preview: string;
};

/** 一个领域目录的概览。镜像 `memory::MemoryDomain`。 */
export type MemoryDomain = {
  dir: string;
  title: string;
  hint: string;
  /** 这个目录下全部文章的字数合计。 */
  chars: number;
  docs: MemoryDoc[];
};

/** 整理进度。镜像 `memory::State`。 */
export type MemoryProgress = {
  /** 已经整理到哪一天；空串 = 还没整理过。 */
  last_day: string;
};

export const listMemoryFiles = () => invoke<MemoryDomain[]>("memory_files");

export const readMemoryFile = (dir: string, file: string) =>
  invoke<string>("memory_file_read", { dir, file });

export const memoryProgress = () => invoke<MemoryProgress>("memory_progress");

/** 手动整理：把还没读过的日记交给「记忆整理」会话，返回会话 id；没有新日记返回 null。 */
export const consolidateMemory = () => invoke<string | null>("memory_consolidate");

/** 从历史对话与本机数据建立第一版档案：开一条会话去做，返回会话 id。 */
export const bootstrapMemory = () => invoke<string>("memory_bootstrap");
