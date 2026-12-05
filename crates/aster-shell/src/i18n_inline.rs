//! The words of the inline AI prompt (Cmd+Shift+I in a Markdown tab, a Word
//! tab and a sheet; the "Ask AI…" item of the right-click menu) in every
//! language of the shell. They have a table of their own, like the fill and
//! animation windows, so that `i18n.rs` keeps to the older parts of the
//! interface; a field is one text, a language is one constant, so a missing
//! translation does not compile. Text with a variable part marks it as
//! `{name}` (see [`crate::i18n::fill`]).

use crate::i18n::Language;

/// The texts, one field each.
#[derive(Clone, Copy, Debug)]
pub struct InlineStrings {
    /// The right-click row that sends the selection to the assistant's panel.
    pub menu_ask: &'static str,
    /// The Edit menu's item (and the right-click row under the first): the
    /// small prompt at the caret.
    pub menu_ask_caret: &'static str,
    pub ph_text: &'static str,
    pub ph_formula: &'static str,
    pub hint_ask: &'static str,
    pub hint_stop: &'static str,
    pub hint_accept: &'static str,
    pub writing: &'static str,
    pub notice_selection: &'static str,
    pub notice_nearby: &'static str,
    pub notice_cells: &'static str,
    /// "{provider}": a server on this computer, in a sentence about where
    /// the words go.
    pub local_provider: &'static str,
    pub notice_continue: &'static str,
    pub notice_never: &'static str,
    pub notice_cancel: &'static str,
    pub no_provider: &'static str,
    pub open_settings: &'static str,
    pub too_long: &'static str,
    pub not_formula: &'static str,
    pub outside: &'static str,
    pub formula_result: &'static str,
    pub accept: &'static str,
    pub discard: &'static str,
    pub composing: &'static str,
    pub changed: &'static str,
    pub empty_answer: &'static str,
    pub failed: &'static str,
    pub masked: &'static str,
    pub truncated: &'static str,
    pub refused: &'static str,
    pub editing_cell: &'static str,
}

impl InlineStrings {
    /// Every text with its field name, for the checks of the tests.
    pub fn all(&self) -> Vec<(&'static str, &'static str)> {
        vec![
            ("menu_ask", self.menu_ask),
            ("menu_ask_caret", self.menu_ask_caret),
            ("ph_text", self.ph_text),
            ("ph_formula", self.ph_formula),
            ("hint_ask", self.hint_ask),
            ("hint_stop", self.hint_stop),
            ("hint_accept", self.hint_accept),
            ("writing", self.writing),
            ("notice_selection", self.notice_selection),
            ("notice_nearby", self.notice_nearby),
            ("notice_cells", self.notice_cells),
            ("local_provider", self.local_provider),
            ("notice_continue", self.notice_continue),
            ("notice_never", self.notice_never),
            ("notice_cancel", self.notice_cancel),
            ("no_provider", self.no_provider),
            ("open_settings", self.open_settings),
            ("too_long", self.too_long),
            ("not_formula", self.not_formula),
            ("outside", self.outside),
            ("formula_result", self.formula_result),
            ("accept", self.accept),
            ("discard", self.discard),
            ("composing", self.composing),
            ("changed", self.changed),
            ("empty_answer", self.empty_answer),
            ("failed", self.failed),
            ("masked", self.masked),
            ("truncated", self.truncated),
            ("refused", self.refused),
            ("editing_cell", self.editing_cell),
        ]
    }
}

/// The texts of a language.
pub fn text(language: Language) -> &'static InlineStrings {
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

static ZH_HANS: InlineStrings = InlineStrings {
    menu_ask: "问 AI…",
    menu_ask_caret: "在光标处问 AI…",
    ph_text: "告诉 AI 要怎么写，例如：把这段改得正式一点",
    ph_formula: "说说这个单元格要算什么，例如：B 列的合计",
    hint_ask: "回车 提问    Esc 关闭",
    hint_stop: "Esc 停止",
    hint_accept: "回车或 Tab 接受    改一改再回车重新提问    Esc 放弃",
    writing: "AI 正在写…",
    notice_selection: "这会把选中的文字发送给{provider}。",
    notice_nearby: "这会把光标附近的文字发送给{provider}。",
    notice_cells: "这会把这个单元格附近的内容发送给{provider}。",
    local_provider: "本机上的{provider}",
    notice_continue: "继续",
    notice_never: "不再提示",
    notice_cancel: "取消",
    no_provider: "还没有设置 AI 服务：先选一个服务、填好模型（和密钥）。",
    open_settings: "打开助手设置",
    too_long: "选中的文字太长（最多 {limit} 个字符），请选短一些。",
    not_formula: "这不是一个公式，不能放进单元格。",
    outside: "这个公式可能引用工作簿以外的东西，不能放进单元格。",
    formula_result: "结果：{value}",
    accept: "接受",
    discard: "放弃",
    composing: "输入法正在输入，请先完成输入再接受。",
    changed: "文档在这期间有改动，请重新提问。",
    empty_answer: "模型没有给出内容。",
    failed: "出错了：{message}",
    masked: "发送前已遮住 {count} 处疑似密钥。",
    truncated: "回答在长度上限处被截断。",
    refused: "模型拒绝回答。",
    editing_cell: "正在输入这个单元格，先按回车或 Esc 结束输入。",
};

static ZH_HANT: InlineStrings = InlineStrings {
    menu_ask: "問 AI…",
    menu_ask_caret: "在游標處問 AI…",
    ph_text: "告訴 AI 要怎麼寫，例如：把這段改得正式一點",
    ph_formula: "說說這個儲存格要算什麼，例如：B 欄的合計",
    hint_ask: "Enter 提問    Esc 關閉",
    hint_stop: "Esc 停止",
    hint_accept: "Enter 或 Tab 接受    修改後按 Enter 重新提問    Esc 放棄",
    writing: "AI 正在寫…",
    notice_selection: "這會把選取的文字傳送給{provider}。",
    notice_nearby: "這會把游標附近的文字傳送給{provider}。",
    notice_cells: "這會把這個儲存格附近的內容傳送給{provider}。",
    local_provider: "本機上的{provider}",
    notice_continue: "繼續",
    notice_never: "不再提示",
    notice_cancel: "取消",
    no_provider: "還沒有設定 AI 服務：請先選一個服務、填好模型（和金鑰）。",
    open_settings: "開啟助理設定",
    too_long: "選取的文字太長（最多 {limit} 個字元），請選短一些。",
    not_formula: "這不是公式，不能放進儲存格。",
    outside: "這個公式可能參照活頁簿以外的東西，不能放進儲存格。",
    formula_result: "結果：{value}",
    accept: "接受",
    discard: "放棄",
    composing: "輸入法正在輸入，請先完成輸入再接受。",
    changed: "文件在這段期間有變動，請重新提問。",
    empty_answer: "模型沒有給出內容。",
    failed: "發生錯誤：{message}",
    masked: "傳送前已遮住 {count} 處疑似金鑰。",
    truncated: "回答在長度上限處被截斷。",
    refused: "模型拒絕回答。",
    editing_cell: "正在輸入這個儲存格，請先按 Enter 或 Esc 結束輸入。",
};

static JA: InlineStrings = InlineStrings {
    menu_ask: "AI に質問…",
    menu_ask_caret: "カーソル位置で AI に質問…",
    ph_text: "AI に頼むことを入力。例：この段落をもっと丁寧に",
    ph_formula: "このセルで計算したいことを入力。例：B 列の合計",
    hint_ask: "Enter で質問    Esc で閉じる",
    hint_stop: "Esc で停止",
    hint_accept: "Enter または Tab で採用    直して Enter で聞き直し    Esc で破棄",
    writing: "AI が書いています…",
    notice_selection: "選択した文字を{provider}に送信します。",
    notice_nearby: "カーソル付近の文字を{provider}に送信します。",
    notice_cells: "このセル付近の内容を{provider}に送信します。",
    local_provider: "このコンピュータ上の{provider}",
    notice_continue: "続ける",
    notice_never: "今後は表示しない",
    notice_cancel: "キャンセル",
    no_provider: "AI サービスが未設定です。サービスとモデル（と API キー）を設定してください。",
    open_settings: "アシスタントの設定を開く",
    too_long: "選択した文字が長すぎます（最大 {limit} 文字）。短く選択してください。",
    not_formula: "数式ではないため、セルに入れられません。",
    outside: "この数式はブック外を参照する可能性があるため、セルに入れられません。",
    formula_result: "結果：{value}",
    accept: "採用",
    discard: "破棄",
    composing: "入力中です。入力を確定してから採用してください。",
    changed: "その間に文書が変更されました。もう一度質問してください。",
    empty_answer: "モデルから内容が返りませんでした。",
    failed: "エラー：{message}",
    masked: "送信前に秘密情報らしきものを {count} 件伏せました。",
    truncated: "回答が長さの上限で途切れました。",
    refused: "モデルが回答を拒否しました。",
    editing_cell: "このセルを入力中です。Enter か Esc で入力を終えてください。",
};

static EN: InlineStrings = InlineStrings {
    menu_ask: "Ask AI…",
    menu_ask_caret: "Ask AI at the caret…",
    ph_text: "Tell the AI what to write, for example: make this paragraph more formal",
    ph_formula: "Say what this cell should work out, for example: the total of column B",
    hint_ask: "Enter asks    Esc closes",
    hint_stop: "Esc stops",
    hint_accept: "Enter or Tab accepts    edit and press Enter to ask again    Esc discards",
    writing: "The AI is writing…",
    notice_selection: "This sends the selected text to {provider}.",
    notice_nearby: "This sends the text near the caret to {provider}.",
    notice_cells: "This sends the cells near this one to {provider}.",
    local_provider: "{provider} on this computer",
    notice_continue: "Continue",
    notice_never: "Don't ask again",
    notice_cancel: "Cancel",
    no_provider: "No AI service is set up yet: choose a service and a model (and a key).",
    open_settings: "Open assistant settings",
    too_long: "The selected text is too long (at most {limit} characters). Select less.",
    not_formula: "That is not a formula, so it cannot go into the cell.",
    outside: "That formula could reach outside the workbook, so it cannot go into the cell.",
    formula_result: "Result: {value}",
    accept: "Accept",
    discard: "Discard",
    composing: "An input method is composing. Finish typing before accepting.",
    changed: "The document changed in the meantime. Ask again.",
    empty_answer: "The model gave no text.",
    failed: "Something went wrong: {message}",
    masked: "{count} likely secrets were masked before sending.",
    truncated: "The answer was cut off at the length limit.",
    refused: "The model declined to answer.",
    editing_cell: "This cell is being typed into. Press Enter or Esc to finish first.",
};

static FR: InlineStrings = InlineStrings {
    menu_ask: "Demander à l'IA…",
    menu_ask_caret: "Demander à l'IA au curseur…",
    ph_text: "Dites à l'IA quoi écrire, par exemple : rends ce paragraphe plus formel",
    ph_formula: "Dites ce que cette cellule doit calculer, par exemple : le total de la colonne B",
    hint_ask: "Entrée demande    Échap ferme",
    hint_stop: "Échap arrête",
    hint_accept: "Entrée ou Tab accepte    modifiez puis Entrée pour redemander    Échap abandonne",
    writing: "L'IA écrit…",
    notice_selection: "Le texte sélectionné sera envoyé à {provider}.",
    notice_nearby: "Le texte proche du curseur sera envoyé à {provider}.",
    notice_cells: "Les cellules proches de celle-ci seront envoyées à {provider}.",
    local_provider: "{provider} sur cet ordinateur",
    notice_continue: "Continuer",
    notice_never: "Ne plus demander",
    notice_cancel: "Annuler",
    no_provider: "Aucun service d'IA n'est configuré : choisissez un service et un modèle (et une clé).",
    open_settings: "Ouvrir les réglages de l'assistant",
    too_long: "Le texte sélectionné est trop long ({limit} caractères au plus). Sélectionnez moins.",
    not_formula: "Ce n'est pas une formule : elle ne peut pas aller dans la cellule.",
    outside: "Cette formule pourrait atteindre l'extérieur du classeur : elle ne peut pas aller dans la cellule.",
    formula_result: "Résultat : {value}",
    accept: "Accepter",
    discard: "Abandonner",
    composing: "Une méthode de saisie est en cours. Terminez la saisie avant d'accepter.",
    changed: "Le document a changé entre-temps. Redemandez.",
    empty_answer: "Le modèle n'a donné aucun texte.",
    failed: "Une erreur s'est produite : {message}",
    masked: "{count} secrets probables ont été masqués avant l'envoi.",
    truncated: "La réponse a été coupée à la limite de longueur.",
    refused: "Le modèle a refusé de répondre.",
    editing_cell: "Cette cellule est en cours de saisie. Appuyez d'abord sur Entrée ou Échap.",
};

static DE: InlineStrings = InlineStrings {
    menu_ask: "KI fragen…",
    menu_ask_caret: "KI an der Schreibmarke fragen…",
    ph_text: "Sagen Sie der KI, was sie schreiben soll, z. B.: Mach diesen Absatz förmlicher",
    ph_formula: "Sagen Sie, was diese Zelle berechnen soll, z. B.: die Summe der Spalte B",
    hint_ask: "Eingabe fragt    Esc schließt",
    hint_stop: "Esc stoppt",
    hint_accept: "Eingabe oder Tab übernimmt    ändern und Eingabe fragt neu    Esc verwirft",
    writing: "Die KI schreibt…",
    notice_selection: "Dadurch wird der markierte Text an {provider} gesendet.",
    notice_nearby: "Dadurch wird der Text nahe der Einfügemarke an {provider} gesendet.",
    notice_cells: "Dadurch werden die Zellen in der Nähe dieser Zelle an {provider} gesendet.",
    local_provider: "{provider} auf diesem Computer",
    notice_continue: "Weiter",
    notice_never: "Nicht mehr fragen",
    notice_cancel: "Abbrechen",
    no_provider: "Es ist noch kein KI-Dienst eingerichtet: Wählen Sie einen Dienst und ein Modell (und einen Schlüssel).",
    open_settings: "Assistenten-Einstellungen öffnen",
    too_long: "Der markierte Text ist zu lang (höchstens {limit} Zeichen). Markieren Sie weniger.",
    not_formula: "Das ist keine Formel und kann nicht in die Zelle.",
    outside: "Diese Formel könnte über die Arbeitsmappe hinausgreifen und kann nicht in die Zelle.",
    formula_result: "Ergebnis: {value}",
    accept: "Übernehmen",
    discard: "Verwerfen",
    composing: "Eine Eingabemethode ist aktiv. Beenden Sie die Eingabe vor dem Übernehmen.",
    changed: "Das Dokument wurde inzwischen geändert. Fragen Sie erneut.",
    empty_answer: "Das Modell hat keinen Text geliefert.",
    failed: "Es ist ein Fehler aufgetreten: {message}",
    masked: "{count} mögliche Geheimnisse wurden vor dem Senden maskiert.",
    truncated: "Die Antwort wurde an der Längengrenze abgeschnitten.",
    refused: "Das Modell hat die Antwort verweigert.",
    editing_cell: "In diese Zelle wird gerade getippt. Beenden Sie die Eingabe mit Eingabe oder Esc.",
};

static ES: InlineStrings = InlineStrings {
    menu_ask: "Preguntar a la IA…",
    menu_ask_caret: "Preguntar a la IA en el cursor…",
    ph_text: "Dile a la IA qué escribir, por ejemplo: haz este párrafo más formal",
    ph_formula: "Di qué debe calcular esta celda, por ejemplo: el total de la columna B",
    hint_ask: "Intro pregunta    Esc cierra",
    hint_stop: "Esc detiene",
    hint_accept: "Intro o Tab acepta    edita y pulsa Intro para preguntar de nuevo    Esc descarta",
    writing: "La IA está escribiendo…",
    notice_selection: "Esto envía el texto seleccionado a {provider}.",
    notice_nearby: "Esto envía el texto cercano al cursor a {provider}.",
    notice_cells: "Esto envía las celdas cercanas a esta a {provider}.",
    local_provider: "{provider} en este equipo",
    notice_continue: "Continuar",
    notice_never: "No volver a preguntar",
    notice_cancel: "Cancelar",
    no_provider: "Aún no hay ningún servicio de IA configurado: elige un servicio y un modelo (y una clave).",
    open_settings: "Abrir los ajustes del asistente",
    too_long: "El texto seleccionado es demasiado largo (máximo {limit} caracteres). Selecciona menos.",
    not_formula: "Eso no es una fórmula, así que no puede ir en la celda.",
    outside: "Esa fórmula podría llegar fuera del libro, así que no puede ir en la celda.",
    formula_result: "Resultado: {value}",
    accept: "Aceptar",
    discard: "Descartar",
    composing: "Un método de entrada está componiendo. Termina de escribir antes de aceptar.",
    changed: "El documento cambió mientras tanto. Pregunta de nuevo.",
    empty_answer: "El modelo no dio ningún texto.",
    failed: "Algo salió mal: {message}",
    masked: "Se ocultaron {count} posibles secretos antes de enviar.",
    truncated: "La respuesta se cortó en el límite de longitud.",
    refused: "El modelo se negó a responder.",
    editing_cell: "Se está escribiendo en esta celda. Pulsa Intro o Esc para terminar primero.",
};

static KO: InlineStrings = InlineStrings {
    menu_ask: "AI에게 묻기…",
    menu_ask_caret: "커서 위치에서 AI에게 묻기…",
    ph_text: "AI에게 쓸 내용을 알려 주세요. 예: 이 문단을 더 격식 있게",
    ph_formula: "이 셀에서 계산할 내용을 알려 주세요. 예: B열의 합계",
    hint_ask: "Enter 질문    Esc 닫기",
    hint_stop: "Esc 중지",
    hint_accept: "Enter 또는 Tab 적용    고친 뒤 Enter로 다시 질문    Esc 버리기",
    writing: "AI가 쓰는 중…",
    notice_selection: "선택한 글을 {provider}에 보냅니다.",
    notice_nearby: "커서 근처의 글을 {provider}에 보냅니다.",
    notice_cells: "이 셀 근처의 내용을 {provider}에 보냅니다.",
    local_provider: "이 컴퓨터의 {provider}",
    notice_continue: "계속",
    notice_never: "다시 묻지 않음",
    notice_cancel: "취소",
    no_provider: "AI 서비스가 아직 설정되지 않았습니다. 서비스와 모델(그리고 키)을 설정하세요.",
    open_settings: "어시스턴트 설정 열기",
    too_long: "선택한 글이 너무 깁니다(최대 {limit}자). 더 짧게 선택하세요.",
    not_formula: "수식이 아니므로 셀에 넣을 수 없습니다.",
    outside: "이 수식은 통합 문서 밖을 참조할 수 있어 셀에 넣을 수 없습니다.",
    formula_result: "결과: {value}",
    accept: "적용",
    discard: "버리기",
    composing: "입력기가 입력 중입니다. 입력을 마친 뒤 적용하세요.",
    changed: "그동안 문서가 바뀌었습니다. 다시 질문하세요.",
    empty_answer: "모델이 내용을 주지 않았습니다.",
    failed: "오류가 발생했습니다: {message}",
    masked: "전송 전에 비밀 정보로 보이는 {count}건을 가렸습니다.",
    truncated: "답변이 길이 제한에서 잘렸습니다.",
    refused: "모델이 답변을 거부했습니다.",
    editing_cell: "이 셀에 입력 중입니다. 먼저 Enter 또는 Esc로 끝내세요.",
};

#[cfg(test)]
mod tests {
    use super::*;

    fn placeholders(text: &str) -> Vec<String> {
        let mut found = Vec::new();
        let mut rest = text;
        while let Some(open) = rest.find('{') {
            let Some(close) = rest[open..].find('}') else {
                break;
            };
            found.push(rest[open..open + close + 1].to_owned());
            rest = &rest[open + close + 1..];
        }
        found
    }

    #[test]
    fn every_language_has_every_text_with_the_same_placeholders() {
        let english = text(Language::En).all();
        for language in Language::ALL {
            let own = text(language).all();
            for ((name, text), (_, original)) in own.iter().zip(&english) {
                assert!(!text.is_empty(), "{language:?} {name}");
                assert_eq!(
                    placeholders(text),
                    placeholders(original),
                    "{language:?} {name}"
                );
            }
        }
    }

    #[test]
    fn the_languages_differ_from_one_another() {
        let mut seen = std::collections::HashSet::new();
        for language in Language::ALL {
            assert!(seen.insert(text(language).menu_ask), "{language:?}");
            assert_ne!(text(language).menu_ask, text(language).menu_ask_caret);
        }
    }
}
