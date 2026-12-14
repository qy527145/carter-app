import { invoke } from "@tauri-apps/api/core";

// ---------------------------------------------------------------------------
// 个人日记
// ---------------------------------------------------------------------------

/** 日记列表里的一行。镜像 `diary::DiaryDay`。 */
export type DiaryDay = {
  day: string;
  /** 这一天日记的字符数。 */
  chars: number;
  /** 事实行数（`- ` 开头的行）。 */
  lines: number;
  /** 第一行事实，列表上预览。 */
  preview: string;
};

/** 还没整理成日记的原料。镜像 `diary::PendingView`。 */
export type DiaryPending = {
  records: number;
  /** 覆盖了哪几天（旧的在前）。 */
  days: string[];
};

export const listDiaries = () => invoke<DiaryDay[]>("diary_list");

export const readDiary = (day: string) => invoke<string | null>("diary_read", { day });

export const diaryPending = () => invoke<DiaryPending>("diary_pending");

/** 手动整理。不给 `day` 就把所有待整理的都写掉（包括今天），返回写了几行。 */
export const writeDiary = (day?: string) => invoke<number>("diary_write", { day: day ?? null });
