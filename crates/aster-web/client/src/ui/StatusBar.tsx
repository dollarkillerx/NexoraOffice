// The status area: sum, average and count of the selected numbers, and the
// state of the connection.

import { selectionStats } from "../store/stats";
import type { DocStore } from "../store/doc";
import type { DocShell } from "../store/shell";
import { useT } from "./ctx";
import { useSelector, shallowEqual } from "./hooks";

function number(n: number): string {
  return new Intl.NumberFormat(undefined, { maximumFractionDigits: 4 }).format(n);
}

export function StatusBar({ store, phone }: { store: DocStore; phone: boolean }) {
  const t = useT();
  const stats = useSelector(
    store,
    (s) => {
      const cells = s.data?.sheets.get(s.activeSheet)?.cells;
      if (!cells || (s.range.r0 === s.range.r1 && s.range.c0 === s.range.c1)) return { count: 0, sum: 0, average: -1 };
      const r = selectionStats(cells, s.range);
      return { count: r.count, sum: r.sum, average: r.average ?? -1 };
    },
    shallowEqual,
  );
  return (
    <div className="status-bar">
      {stats.count > 0 && !phone && (
        <span className="stats">
          {t("status.sum")} {number(stats.sum)}
          <i aria-hidden="true">·</i>
          {t("status.average")} {number(stats.average)}
          <i aria-hidden="true">·</i>
          {t("status.count")} {stats.count}
        </span>
      )}
      <ConnectionDot store={store} />
    </div>
  );
}

export function ConnectionDot({ store }: { store: DocShell }) {
  const t = useT();
  const { connection, waiting } = useSelector(store, (s) => ({ connection: s.connection, waiting: s.unsaved }), shallowEqual);
  const text =
    connection === "online" ? t("conn.online") : connection === "connecting" ? t("conn.connecting") : t("conn.offline");
  return (
    <span className={`conn ${connection}`} role="status" title={waiting > 0 ? t("conn.waiting", { n: waiting }) : undefined}>
      <span className="dot" aria-hidden="true" />
      {text}
      {connection !== "online" && waiting > 0 ? ` · ${t("conn.waiting", { n: waiting })}` : ""}
    </span>
  );
}
