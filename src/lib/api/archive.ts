import { invoke } from "@tauri-apps/api/core";

// ---------------------------------------------------------------------------
// 个人档案：从日记里整理出来的领域文件
// ---------------------------------------------------------------------------

/** 一个领域文件的概览。镜像 `memory::MemoryFile`。 */
export type MemoryFile = {
  file: string;
  title: string;
  hint: string;
  /** 事实行数。 */
  lines: number;
  chars: number;
  preview: string;
};

/** 整理进度。镜像 `memory::State`。 */
export type MemoryProgress = {
  /** 已经整理到哪一天；空串 = 还没整理过。 */
  last_day: string;
};

/** 一次整理的账。镜像 `memory::Summary`。 */
export type MemorySummary = {
  days: string[];
  files: { file: string; lines: number }[];
  /** 被校验丢掉的行数（没出处、太长、重复）。 */
  dropped: number;
};

export const listMemoryFiles = () => invoke<MemoryFile[]>("memory_files");

export const readMemoryFile = (name: string) => invoke<string | null>("memory_file_read", { name });

export const memoryProgress = () => invoke<MemoryProgress>("memory_progress");

/** 手动整理：把还没读过的日记交给「记忆整理」会话，返回会话 id；没有新日记返回 null。 */
export const consolidateMemory = () => invoke<string | null>("memory_consolidate");

/** 从历史对话与本机数据建立第一版档案：开一条会话去做，返回会话 id。 */
export const bootstrapMemory = () => invoke<string>("memory_bootstrap");
