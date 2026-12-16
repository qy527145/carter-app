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
  /**
   * 指针动作能不能在不动系统光标、不改焦点的前提下投递。
   * macOS 上是 true（`CGEventPostToPid`），用户可以完全无感地让 agent 点东西。
   */
  background_pointer: boolean;
  system_input: boolean;
  /**
   * 系统级权限（macOS 的辅助功能 / 屏幕录制）。Windows 上是空表。
   * 授权表管「能不能操作这个程序」，这里管「系统让不让这个进程操作别的程序」。
   */
  permissions: CuaPermission[];
  grants_path: string;
  /** 不能用时的一句原因，直接摆到界面上。 */
  reason: string | null;
};

export type CuaPermission = {
  /** 机器名：`accessibility` / `screen_recording`。 */
  kind: string;
  name: string;
  granted: boolean;
  /** 没授予时去哪打开、为什么需要它。 */
  hint: string;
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

/**
 * 申请一项系统权限。macOS 上会弹系统对话框并把用户送到对应的设置页；
 * 返回值是申请后的完整权限表 —— 屏幕录制通常要重启应用才生效，所以
 * `granted` 仍可能是 false。
 */
export function requestCuaPermission(kind: string): Promise<CuaPermission[]> {
  return invoke<CuaPermission[]>("request_cua_permission", { kind });
}

export function setCuaGrant(app: string, allow: boolean): Promise<void> {
  return invoke<void>("set_cua_grant", { app, allow });
}

export function revokeCuaGrant(app: string): Promise<void> {
  return invoke<void>("revoke_cua_grant", { app });
}
