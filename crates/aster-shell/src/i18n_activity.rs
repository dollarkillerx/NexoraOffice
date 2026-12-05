//! The words of the activity page (the log of what the assistant and MCP
//! clients did) and of the MCP client list and client snippets, in every
//! language of the shell. The page lives in `ui/activity.slint`; the table
//! has its own file so that `i18n.rs` stays about the rest of the
//! interface. A test checks that no text is empty and that every
//! placeholder is in every language.

use crate::i18n::Language;

/// Every text of the activity page and the MCP client list, in one language.
#[derive(Debug, PartialEq, Eq)]
pub struct ActivityText {
    pub title: &'static str,
    pub open_folder: &'static str,
    pub who_label: &'static str,
    pub who_all: &'static str,
    pub who_assistant: &'static str,
    pub outcome_label: &'static str,
    pub outcome_all: &'static str,
    pub out_allowed: &'static str,
    pub out_approved: &'static str,
    pub out_denied: &'static str,
    pub out_hidden: &'static str,
    pub out_failed: &'static str,
    pub out_cancelled: &'static str,
    pub load_more: &'static str,
    pub empty: &'static str,
    pub no_log: &'static str,
    /// "{error}".
    pub read_failed: &'static str,
    /// "{count}".
    pub broken: &'static str,
    /// "{count}".
    pub limit_reached: &'static str,
    pub privacy: &'static str,
    pub client_stdio: &'static str,
    /// "{time}".
    pub client_since: &'static str,
    /// "{time}".
    pub client_last: &'static str,
    pub client_never: &'static str,
    /// "{count}".
    pub client_calls: &'static str,
    /// "{count}".
    pub client_running: &'static str,
    pub copy: &'static str,
    /// "{file}".
    pub snippet_in_file: &'static str,
    pub snippet_command: &'static str,
}

impl ActivityText {
    /// Every text with its field's name (for the tests).
    pub fn fields(&self) -> Vec<(&'static str, &'static str)> {
        vec![
            ("title", self.title),
            ("open_folder", self.open_folder),
            ("who_label", self.who_label),
            ("who_all", self.who_all),
            ("who_assistant", self.who_assistant),
            ("outcome_label", self.outcome_label),
            ("outcome_all", self.outcome_all),
            ("out_allowed", self.out_allowed),
            ("out_approved", self.out_approved),
            ("out_denied", self.out_denied),
            ("out_hidden", self.out_hidden),
            ("out_failed", self.out_failed),
            ("out_cancelled", self.out_cancelled),
            ("load_more", self.load_more),
            ("empty", self.empty),
            ("no_log", self.no_log),
            ("read_failed", self.read_failed),
            ("broken", self.broken),
            ("limit_reached", self.limit_reached),
            ("privacy", self.privacy),
            ("client_stdio", self.client_stdio),
            ("client_since", self.client_since),
            ("client_last", self.client_last),
            ("client_never", self.client_never),
            ("client_calls", self.client_calls),
            ("client_running", self.client_running),
            ("copy", self.copy),
            ("snippet_in_file", self.snippet_in_file),
            ("snippet_command", self.snippet_command),
        ]
    }
}

/// Every text of a language.
pub fn text(language: Language) -> &'static ActivityText {
    match language {
        Language::ZhHans => &ZH_HANS,
        Language::ZhHant => &ZH_HANT,
        Language::Ja => &JA,
        Language::En => &EN,
        Language::Fr => &FR,
        Language::De => &DE,
        Language::Es => &ES,
        Language::Ko => &KO,
    }
}

pub static ZH_HANS: ActivityText = ActivityText {
    title: "活动记录",
    open_folder: "在文件夹中显示",
    who_label: "来源",
    who_all: "全部",
    who_assistant: "内置助手",
    outcome_label: "结果",
    outcome_all: "全部",
    out_allowed: "已允许",
    out_approved: "已批准",
    out_denied: "已拒绝",
    out_hidden: "不可见",
    out_failed: "失败",
    out_cancelled: "已取消",
    load_more: "加载更早的记录",
    empty: "没有符合条件的记录。",
    no_log: "没有找到活动记录文件。",
    read_failed: "无法读取活动记录：{error}",
    broken: "有 {count} 行无法读取，已跳过。",
    limit_reached: "已显示 {count} 条；更早的记录请在文件夹中查看。",
    privacy: "记录只包含谁在何时调用了哪个工具以及结果；文字内容只记长度，不保存内容，也不记耗时。",
    client_stdio: "通过 stdio 桥接（aster-mcp）连接",
    client_since: "连接于 {time}",
    client_last: "最近调用 {time}",
    client_never: "尚未调用",
    client_calls: "共 {count} 次调用",
    client_running: "{count} 个正在运行",
    copy: "复制",
    snippet_in_file: "写入 {file}",
    snippet_command: "在终端运行",
};

pub static ZH_HANT: ActivityText = ActivityText {
    title: "活動記錄",
    open_folder: "在資料夾中顯示",
    who_label: "來源",
    who_all: "全部",
    who_assistant: "內建助理",
    outcome_label: "結果",
    outcome_all: "全部",
    out_allowed: "已允許",
    out_approved: "已核准",
    out_denied: "已拒絕",
    out_hidden: "不可見",
    out_failed: "失敗",
    out_cancelled: "已取消",
    load_more: "載入更早的記錄",
    empty: "沒有符合條件的記錄。",
    no_log: "找不到活動記錄檔。",
    read_failed: "無法讀取活動記錄：{error}",
    broken: "有 {count} 行無法讀取，已略過。",
    limit_reached: "已顯示 {count} 筆；更早的記錄請在資料夾中查看。",
    privacy: "記錄只包含誰在何時呼叫了哪個工具以及結果；文字內容只記長度，不儲存內容，也不記耗時。",
    client_stdio: "透過 stdio 橋接（aster-mcp）連線",
    client_since: "連線於 {time}",
    client_last: "最近呼叫 {time}",
    client_never: "尚未呼叫",
    client_calls: "共 {count} 次呼叫",
    client_running: "{count} 個執行中",
    copy: "複製",
    snippet_in_file: "寫入 {file}",
    snippet_command: "在終端機執行",
};

pub static JA: ActivityText = ActivityText {
    title: "アクティビティ",
    open_folder: "フォルダーで表示",
    who_label: "実行者",
    who_all: "すべて",
    who_assistant: "内蔵アシスタント",
    outcome_label: "結果",
    outcome_all: "すべて",
    out_allowed: "許可",
    out_approved: "承認",
    out_denied: "拒否",
    out_hidden: "非表示",
    out_failed: "失敗",
    out_cancelled: "キャンセル",
    load_more: "さらに古い記録を読み込む",
    empty: "条件に合う記録はありません。",
    no_log: "アクティビティの記録ファイルが見つかりません。",
    read_failed: "アクティビティを読み込めません: {error}",
    broken: "読み取れない行が {count} 行あり、スキップしました。",
    limit_reached: "{count} 件を表示しました。これより古い記録はフォルダーで確認してください。",
    privacy: "記録するのは、いつ誰がどのツールを呼び出し、どうなったかだけです。文章は長さだけを記録し、内容も所要時間も保存しません。",
    client_stdio: "stdio ブリッジ (aster-mcp) 経由で接続",
    client_since: "接続: {time}",
    client_last: "最後の呼び出し: {time}",
    client_never: "呼び出しはまだありません",
    client_calls: "呼び出し {count} 回",
    client_running: "実行中 {count} 件",
    copy: "コピー",
    snippet_in_file: "{file} に書き込む",
    snippet_command: "ターミナルで実行",
};

pub static EN: ActivityText = ActivityText {
    title: "Activity",
    open_folder: "Show in Folder",
    who_label: "Caller",
    who_all: "All",
    who_assistant: "Built-in assistant",
    outcome_label: "Result",
    outcome_all: "All",
    out_allowed: "Allowed",
    out_approved: "Approved",
    out_denied: "Denied",
    out_hidden: "Hidden",
    out_failed: "Failed",
    out_cancelled: "Cancelled",
    load_more: "Load earlier records",
    empty: "No records match.",
    no_log: "The activity log file was not found.",
    read_failed: "Could not read the activity log: {error}",
    broken: "{count} lines could not be read and were skipped.",
    limit_reached: "Showing {count} records; look in the folder for earlier ones.",
    privacy: "The log holds who called which tool, when, and how it ended. Text is recorded by its length only, never its content, and call duration is not recorded.",
    client_stdio: "Connected through the stdio bridge (aster-mcp)",
    client_since: "Connected {time}",
    client_last: "Last call {time}",
    client_never: "No calls yet",
    client_calls: "{count} calls in all",
    client_running: "{count} running now",
    copy: "Copy",
    snippet_in_file: "Goes into {file}",
    snippet_command: "Run in a terminal",
};

pub static FR: ActivityText = ActivityText {
    title: "Activité",
    open_folder: "Afficher dans le dossier",
    who_label: "Appelant",
    who_all: "Tous",
    who_assistant: "Assistant intégré",
    outcome_label: "Résultat",
    outcome_all: "Tous",
    out_allowed: "Autorisé",
    out_approved: "Approuvé",
    out_denied: "Refusé",
    out_hidden: "Masqué",
    out_failed: "Échec",
    out_cancelled: "Annulé",
    load_more: "Charger les entrées plus anciennes",
    empty: "Aucune entrée ne correspond.",
    no_log: "Le fichier d’activité est introuvable.",
    read_failed: "Impossible de lire le journal d’activité : {error}",
    broken: "{count} lignes illisibles ont été ignorées.",
    limit_reached: "{count} entrées affichées ; les plus anciennes sont dans le dossier.",
    privacy: "Le journal indique qui a appelé quel outil, quand, et comment l’appel s’est terminé. Un texte n’est noté que par sa longueur, jamais son contenu, et la durée n’est pas notée.",
    client_stdio: "Connecté par le pont stdio (aster-mcp)",
    client_since: "Connecté {time}",
    client_last: "Dernier appel {time}",
    client_never: "Aucun appel pour l’instant",
    client_calls: "{count} appels au total",
    client_running: "{count} en cours",
    copy: "Copier",
    snippet_in_file: "À placer dans {file}",
    snippet_command: "À lancer dans un terminal",
};

pub static DE: ActivityText = ActivityText {
    title: "Aktivität",
    open_folder: "Im Ordner anzeigen",
    who_label: "Aufrufer",
    who_all: "Alle",
    who_assistant: "Eingebauter Assistent",
    outcome_label: "Ergebnis",
    outcome_all: "Alle",
    out_allowed: "Erlaubt",
    out_approved: "Genehmigt",
    out_denied: "Abgelehnt",
    out_hidden: "Verborgen",
    out_failed: "Fehlgeschlagen",
    out_cancelled: "Abgebrochen",
    load_more: "Ältere Einträge laden",
    empty: "Keine passenden Einträge.",
    no_log: "Die Aktivitätsdatei wurde nicht gefunden.",
    read_failed: "Das Aktivitätsprotokoll konnte nicht gelesen werden: {error}",
    broken: "{count} Zeilen waren nicht lesbar und wurden übersprungen.",
    limit_reached: "{count} Einträge angezeigt; ältere stehen im Ordner.",
    privacy: "Das Protokoll hält fest, wer wann welches Werkzeug aufgerufen hat und wie es ausging. Texte werden nur mit ihrer Länge erfasst, nie mit ihrem Inhalt; die Dauer wird nicht erfasst.",
    client_stdio: "Verbunden über die stdio-Brücke (aster-mcp)",
    client_since: "Verbunden {time}",
    client_last: "Letzter Aufruf {time}",
    client_never: "Noch keine Aufrufe",
    client_calls: "{count} Aufrufe insgesamt",
    client_running: "{count} laufen gerade",
    copy: "Kopieren",
    snippet_in_file: "Gehört in {file}",
    snippet_command: "In einem Terminal ausführen",
};

pub static ES: ActivityText = ActivityText {
    title: "Actividad",
    open_folder: "Mostrar en la carpeta",
    who_label: "Origen",
    who_all: "Todos",
    who_assistant: "Asistente integrado",
    outcome_label: "Resultado",
    outcome_all: "Todos",
    out_allowed: "Permitido",
    out_approved: "Aprobado",
    out_denied: "Denegado",
    out_hidden: "Oculto",
    out_failed: "Fallido",
    out_cancelled: "Cancelado",
    load_more: "Cargar registros anteriores",
    empty: "Ningún registro coincide.",
    no_log: "No se encontró el archivo de actividad.",
    read_failed: "No se pudo leer el registro de actividad: {error}",
    broken: "Se omitieron {count} líneas ilegibles.",
    limit_reached: "Se muestran {count} registros; los anteriores están en la carpeta.",
    privacy: "El registro recoge quién llamó a qué herramienta, cuándo y cómo terminó. Los textos solo se anotan por su longitud, nunca por su contenido, y la duración no se anota.",
    client_stdio: "Conectado por el puente stdio (aster-mcp)",
    client_since: "Conectado {time}",
    client_last: "Última llamada {time}",
    client_never: "Aún sin llamadas",
    client_calls: "{count} llamadas en total",
    client_running: "{count} en curso",
    copy: "Copiar",
    snippet_in_file: "Va en {file}",
    snippet_command: "Ejecutar en una terminal",
};

pub static KO: ActivityText = ActivityText {
    title: "활동 기록",
    open_folder: "폴더에서 보기",
    who_label: "호출자",
    who_all: "전체",
    who_assistant: "내장 어시스턴트",
    outcome_label: "결과",
    outcome_all: "전체",
    out_allowed: "허용됨",
    out_approved: "승인됨",
    out_denied: "거부됨",
    out_hidden: "숨김",
    out_failed: "실패",
    out_cancelled: "취소됨",
    load_more: "이전 기록 더 불러오기",
    empty: "조건에 맞는 기록이 없습니다.",
    no_log: "활동 기록 파일을 찾을 수 없습니다.",
    read_failed: "활동 기록을 읽을 수 없습니다: {error}",
    broken: "읽을 수 없는 줄 {count}개를 건너뛰었습니다.",
    limit_reached: "{count}개를 표시했습니다. 이전 기록은 폴더에서 확인하세요.",
    privacy: "기록에는 누가 언제 어떤 도구를 호출했고 어떻게 끝났는지만 담깁니다. 텍스트는 길이만 기록하고 내용은 저장하지 않으며, 소요 시간도 기록하지 않습니다.",
    client_stdio: "stdio 브리지(aster-mcp)로 연결됨",
    client_since: "연결 시각 {time}",
    client_last: "마지막 호출 {time}",
    client_never: "아직 호출 없음",
    client_calls: "총 {count}회 호출",
    client_running: "실행 중 {count}건",
    copy: "복사",
    snippet_in_file: "{file}에 넣기",
    snippet_command: "터미널에서 실행",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_text_is_filled_in_every_language() {
        for language in Language::ALL {
            for (name, value) in text(language).fields() {
                assert!(!value.trim().is_empty(), "{name} is empty in {language:?}");
            }
        }
    }

    #[test]
    fn the_placeholders_are_in_every_language() {
        let placeholders = [
            ("read_failed", "{error}"),
            ("broken", "{count}"),
            ("limit_reached", "{count}"),
            ("client_since", "{time}"),
            ("client_last", "{time}"),
            ("client_calls", "{count}"),
            ("client_running", "{count}"),
            ("snippet_in_file", "{file}"),
        ];
        for language in Language::ALL {
            let fields = text(language).fields();
            for (name, placeholder) in placeholders {
                let value = fields.iter().find(|(field, _)| *field == name).unwrap().1;
                assert!(
                    value.contains(placeholder),
                    "{name} lacks {placeholder} in {language:?}"
                );
            }
        }
    }

    #[test]
    fn the_outcome_names_differ_within_a_language() {
        for language in Language::ALL {
            let t = text(language);
            let names = [
                t.out_allowed,
                t.out_approved,
                t.out_denied,
                t.out_hidden,
                t.out_failed,
                t.out_cancelled,
            ];
            for (i, a) in names.iter().enumerate() {
                assert!(!names[i + 1..].contains(a), "{a} twice in {language:?}");
            }
        }
    }
}
