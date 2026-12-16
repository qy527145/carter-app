// 渠道页：渠道列表 + 新建/编辑 + 协议对照。

import { AlertTriangle, CircleCheck, CircleX, Plus, Star } from "lucide-react";
import { useState } from "react";
import { proxyBadge } from "../../components/ProxyPicker";
import { Button } from "../../components/ui/Button";
import { Badge, Banner, Card } from "../../components/ui/Panel";
import { type ChannelRow, listChannels } from "../../lib/api";
import { useT } from "../../lib/i18n";
import { presetFor } from "../../lib/protocols";
import { useAsync } from "../../lib/useAsync";
import { useStore } from "../../store";
import { AsyncBody, PageIntro, PageTitle } from "./AsyncBody";
import { ProviderEditor } from "./ProviderEditor";

/** 一个渠道卡片。整块可点，点开编辑。 */
function ChannelCard({ c, onEdit }: { c: ChannelRow; onEdit: () => void }) {
  const t = useT();
  const preset = presetFor(c.kind);
  return (
    <Card onClick={onEdit} className="space-y-2">
      <div className="flex items-center gap-2">
        <span className="text-sm font-medium text-ink">{c.name}</span>
        {c.is_default && (
          <span className="inline-flex items-center gap-1 text-[10px] text-tone-blue">
            <Star size={10} />
            {t("channels.default")}
          </span>
        )}
        <span className="ml-auto flex items-center gap-1.5">
          {/* kind 与 protocol 不同 = 走了别名/兼容映射，两个都要显示，
              否则用户会以为配置写错了。 */}
          {c.kind === c.protocol ? (
            <Badge>{c.protocol}</Badge>
          ) : (
            <span className="flex items-center gap-1">
              <Badge>{c.kind}</Badge>
              <span className="text-[11px] text-dim">→</span>
              <Badge tone="blue">{c.protocol}</Badge>
            </span>
          )}
        </span>
      </div>

      <div className="flex items-center gap-2">
        <div
          className="mono min-w-0 flex-1 truncate text-[11px] text-dim"
          title={c.base_url || t("channels.protocolDefault")}
        >
          {c.base_url || preset?.defaultBaseUrl || t("channels.protocolDefault")}
        </div>
        {/* 渠道自己的代理：跟随默认时不占地方，单独设过才写出来 ——
            否则每张卡都挂一句「跟随默认」，真正需要看的那张反而找不到。 */}
        {proxyBadge(c.proxy_mode, c.proxy_url, t) && (
          <span className="shrink-0 rounded bg-bubble px-1.5 py-0.5 text-[10px] text-dim">
            {proxyBadge(c.proxy_mode, c.proxy_url, t)}
          </span>
        )}
      </div>

      <div className="flex flex-wrap items-center gap-3 text-[11px]">
        {c.has_api_key ? (
          <span className="inline-flex items-center gap-1 text-tone-green">
            <CircleCheck size={11} />
            {t("channels.keySet")}
          </span>
        ) : (
          <span className="inline-flex items-center gap-1 text-dim">
            <CircleX size={11} />
            {t("channels.keyMissing")}
          </span>
        )}
        <span className="text-dim" title={c.models.join("\n")}>
          {t("channels.modelCount", { n: c.models.length })}
        </span>
        {c.supported_server_tools.length > 0 && (
          <span className="text-dim">
            {t("channels.toolCount", { n: c.supported_server_tools.length })}
          </span>
        )}
      </div>

      {/* 声明了、但协议不认的服务端工具 —— 必须显式报出来。
          静默丢弃会让用户以为联网搜索开着，而模型一个结果都拿不到。 */}
      {c.unsupported_server_tools.length > 0 && (
        <div className="flex items-start gap-1.5 rounded-md border border-[var(--warn-border)] bg-[var(--warn-bg)] px-2 py-1.5 text-[11px] leading-relaxed">
          <AlertTriangle size={12} className="icon-optical shrink-0 text-tone-orange" />
          <span>
            {t("channels.unsupported", {
              tools: c.unsupported_server_tools.join(", "),
              protocol: c.protocol,
            })}
          </span>
        </div>
      )}
    </Card>
  );
}

/** 三协议对照。解释了「为什么这个渠道的 web_search 不生效」。 */
function ProtocolNotes() {
  const t = useT();
  return (
    <div className="rounded-xl bg-card p-4">
      <div className="mb-2 text-sm font-medium">{t("channels.protocolsTitle")}</div>
      <div className="space-y-2 text-[11px] leading-relaxed text-dim">
        <div>{t("channels.protocol.anthropic")}</div>
        <div>{t("channels.protocol.responses")}</div>
        <div>{t("channels.protocol.chat")}</div>
        <div className="pt-1">{t("channels.protocol.kind")}</div>
      </div>
    </div>
  );
}

export function ChannelsPage() {
  const t = useT();
  const state = useAsync(listChannels, []);
  const [editing, setEditing] = useState<string | null | undefined>(undefined);
  const appInfo = useStore((s) => s.appInfo);

  return (
    <>
      <div className="mb-4 flex items-center gap-2">
        <PageTitle id="channels" fallback="渠道" className="mb-4" />
        <Button variant="primary" size="sm" className="ml-auto" onClick={() => setEditing(null)}>
          <Plus size={13} />
          {t("channels.new")}
        </Button>
      </div>

      <PageIntro>
        {t("channels.intro", { path: appInfo?.config_path ?? "~/.carter/config.toml" })}
      </PageIntro>

      <div className="space-y-2">
        <AsyncBody state={state} empty={<>{t("channels.empty")}</>}>
          {(channels: ChannelRow[]) => (
            <>
              {channels.map((c) => (
                <ChannelCard key={c.name} c={c} onEdit={() => setEditing(c.name)} />
              ))}
            </>
          )}
        </AsyncBody>
      </div>

      {!state.loading && !state.error && (
        <div className="mt-6">
          <ProtocolNotes />
        </div>
      )}

      {state.loading === false && state.data?.length === 0 && (
        <div className="mt-4">
          <Banner kind="info">{t("channels.noChannelHint")}</Banner>
        </div>
      )}

      {editing !== undefined && (
        <ProviderEditor
          editing={editing}
          onClose={(changed) => {
            setEditing(undefined);
            if (changed) state.reload();
          }}
        />
      )}
    </>
  );
}
