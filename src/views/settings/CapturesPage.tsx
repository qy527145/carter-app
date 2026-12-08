// 「报文」设置页：抓包占了多少盘，以及一键清空。
//
// 抓包是只追加的：每次请求都存一份完整的原始报文（含当时的全部上下文），
// 不随会话压缩变小，也没有上限 —— 所以要有一处能看见它多大、并能清掉。
// 删会话会带走它自己的那份；这里清的是全部。

import { useState } from "react";
import { Button } from "../../components/ui/Button";
import { Card, ConfirmDialog, Section } from "../../components/ui/Panel";
import { captureUsage, clearCaptures } from "../../lib/api";
import { fmtBytes } from "../../lib/format";
import { useT } from "../../lib/i18n";
import { toastError, toastOk } from "../../lib/toast";
import { useAsync } from "../../lib/useAsync";
import { AsyncBody, PageIntro, PageTitle } from "./AsyncBody";

export function CapturesPage() {
  const usage = useAsync(captureUsage, []);
  const [confirming, setConfirming] = useState(false);
  const [clearing, setClearing] = useState(false);

  const t = useT();
  async function clear() {
    setClearing(true);
    try {
      const freed = await clearCaptures();
      toastOk(
        freed.files > 0
          ? t("captures.cleared", { size: fmtBytes(freed.bytes) })
          : t("captures.nothing"),
      );
      setConfirming(false);
    } catch (e) {
      toastError(e);
    } finally {
      setClearing(false);
      // 成败都重新量一遍：删到一半失败时，界面上的数字也该是真的。
      usage.reload();
    }
  }

  return (
    <>
      <PageTitle id="captures" fallback="报文" className="mb-4" />

      <PageIntro>{t("captures.intro")}</PageIntro>

      <Section title={t("captures.disk")}>
        <Card>
          <AsyncBody state={usage} empty={null}>
            {(u) => (
              <div className="flex items-center gap-3">
                <div className="min-w-0">
                  <div className="text-sm text-ink">{fmtBytes(u.bytes)}</div>
                  <div className="mt-0.5 text-[11px] text-dim">
                    {u.files > 0 ? t("captures.files", { n: u.files }) : t("captures.empty")}
                  </div>
                </div>
                <div className="ml-auto flex shrink-0 items-center gap-2">
                  <Button size="sm" variant="ghost" onClick={usage.reload}>
                    {t("captures.refresh")}
                  </Button>
                  <Button
                    size="sm"
                    variant="danger"
                    disabled={u.files === 0}
                    onClick={() => setConfirming(true)}
                  >
                    {t("captures.clearAll")}
                  </Button>
                </div>
              </div>
            )}
          </AsyncBody>
        </Card>
      </Section>

      {confirming && usage.data && (
        <ConfirmDialog
          title={t("captures.clearTitle")}
          danger
          busy={clearing}
          confirmLabel={t("captures.clearLabel", { size: fmtBytes(usage.data.bytes) })}
          message={<>{t("captures.clearMessage", { n: usage.data.files })}</>}
          onConfirm={() => void clear()}
          onCancel={() => setConfirming(false)}
        />
      )}
    </>
  );
}
