import { invoke } from "@tauri-apps/api/core";

// ---------------------------------------------------------------------------
// 电脑操作（computer use）
//
// 授权表存在 `~/.carter-app/cua-grants.json`，默认拒绝：没有记录的应用
// 一律 `APP_ACCESS_DENIED`。这个页面就是让用户能看见并改它。
// ---------------------------------------------------------------------------

export type CuaStatus = {
  /** 当前平台有没有真正能用的驱动。false 时工具池里根本不会出现 `cua`。 */
  supported: boolean;
  platform: string;
  /** 支持的动作名。 */
  methods: string[];
  app_level_accessibility: boolean;
  system_input: boolean;
  grants_path: string;
  /** 不能用时的一句原因，直接摆到界面上。 */
  reason: string | null;
};

export type CuaApp = {
  /** 窗口句柄。只用来此刻定位窗口，不要拿来当授权的键。 */
  id: string;
  /** 稳定身份（可执行文件路径 / bundle id）。授权按它记账。 */
  identity: string;
  name: string;
  pid: number;
};

export type CuaGrantRow = {
  app: string;
  allow: boolean;
};

export function cuaStatus(): Promise<CuaStatus> {
  return invoke<CuaStatus>("cua_status");
}

export function listCuaApps(): Promise<CuaApp[]> {
  return invoke<CuaApp[]>("list_cua_apps");
}

export function listCuaGrants(): Promise<CuaGrantRow[]> {
  return invoke<CuaGrantRow[]>("list_cua_grants");
}

export function setCuaGrant(app: string, allow: boolean): Promise<void> {
  return invoke<void>("set_cua_grant", { app, allow });
}

export function revokeCuaGrant(app: string): Promise<void> {
  return invoke<void>("revoke_cua_grant", { app });
}
