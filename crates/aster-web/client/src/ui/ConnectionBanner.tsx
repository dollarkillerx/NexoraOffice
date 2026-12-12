// A quiet line shown on the home page while the server cannot be reached.

import type { ClientStatus } from "../net/client";
import { useT } from "./ctx";

export function ConnectionBanner({ status }: { status: ClientStatus }) {
  const t = useT();
  if (status === "ready") return null;
  return (
    <p className="banner" role="status">
      <span className="dot" aria-hidden="true" />
      {status === "connecting" ? t("conn.connecting") : t("conn.offline")}
    </p>
  );
}
