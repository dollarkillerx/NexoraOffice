// The strip under the top bar while a saved version is on show: which one,
// a way to restore it (for people who may edit) and a way back to now.
// It serves every kind of document.

import { dateTime } from "../i18n";
import type { DocSession, DocShell } from "../store/shell";
import { useConfirm } from "./confirm";
import { useApp, useT } from "./ctx";
import { toAppError } from "./errors";
import { useSelector } from "./hooks";

export function PreviewBanner({ store, session }: { store: DocShell; session: DocSession }) {
  const t = useT();
  const { lang, toast, showError } = useApp();
  const confirm = useConfirm();
  const pv = useSelector(store, (s) => s.previewVersion);
  const canEdit = useSelector(store, (s) => s.canEdit);
  if (!pv) return null;
  const label = pv.name || t("versions.kind.auto");
  const restore = async () => {
    if (!(await confirm({ title: t("versions.restoreTitle", { name: label }), message: t("versions.restoreBody"), confirm: t("versions.restore") }))) return;
    try {
      await session.restoreVersion(pv.id);
      toast(t("versions.restored"));
    } catch (e) {
      showError(toAppError(e));
    }
  };
  return (
    <div className="preview-banner" role="status">
      <span>{t("versions.banner", { name: label, when: dateTime(pv.at, lang) })}</span>
      <span className="spacer" />
      {canEdit && <button type="button" className="btn" onClick={() => void restore()}>{t("versions.restore")}</button>}
      <button type="button" className="btn primary" onClick={() => session.closePreview()}>{t("versions.backToNow")}</button>
    </div>
  );
}
