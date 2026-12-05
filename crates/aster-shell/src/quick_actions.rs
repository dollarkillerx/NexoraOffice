//! The quick actions of the assistant panel (rewrite, proofread, summarise,
//! continue, translate) for every kind of document: which of them make
//! sense on a kind, and the request each one sends.
//!
//! A request is written for the kind of document in front and names the
//! tools that kind has: Markdown has `replace_selection` and `insert_text`
//! on its lines; a Word document those two on its text, and `read_word` and
//! `replace_paragraphs` for a paragraph; a workbook `read_sheet` and
//! `write_cells`; a presentation `read_slides` and `set_slide_text`; a PDF
//! is only read (`read_pdf`). Each one also says what to act on when nothing
//! is selected: the paragraph with the caret, the cells selected or the cell
//! with the cursor, the slide in front, the first pages of a PDF.
//!
//! Markdown keeps the words of `i18n.rs`. The other kinds are made of the
//! action's neutral sentence (no tool names) and one sentence about the kind,
//! so that a tool name never appears in a request for a kind that has not
//! got it; a test checks that against the catalogue (`ToolSpec::serves`) for
//! every kind, action and language.
//!
//! A button that makes no sense on a kind is not offered there: the panel
//! shows it dimmed with [`note`] as the reason.

use aster_tools::Kind;

use crate::i18n::Language;

/// The five buttons, in the order of the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quick {
    Rewrite,
    Proofread,
    Summarize,
    Continue,
    Translate,
}

impl Quick {
    pub const ALL: [Quick; 5] = [
        Quick::Rewrite,
        Quick::Proofread,
        Quick::Summarize,
        Quick::Continue,
        Quick::Translate,
    ];

    /// The action of the panel's button `index` (0 rewrite, 1 proofread,
    /// 2 summarise, 3 continue, 4 translate).
    pub fn from_index(index: i32) -> Option<Quick> {
        usize::try_from(index)
            .ok()
            .and_then(|i| Quick::ALL.get(i).copied())
    }

    pub fn index(self) -> usize {
        Quick::ALL
            .iter()
            .position(|q| *q == self)
            .unwrap_or_default()
    }

    /// Whether the action changes the document (or would, were it possible).
    fn edits(self) -> bool {
        !matches!(self, Quick::Summarize)
    }
}

/// Why a button is not offered on a kind of document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Continue writing: a workbook has no text to go on with.
    Workbook,
    /// A PDF is read, not edited.
    Pdf,
}

/// Whether the quick action applies to documents of `kind`.
pub fn availability(kind: Kind, action: Quick) -> Result<(), Why> {
    match (kind, action) {
        (Kind::Spreadsheet, Quick::Continue) => Err(Why::Workbook),
        (Kind::Pdf, action) if action.edits() && action != Quick::Translate => Err(Why::Pdf),
        _ => Ok(()),
    }
}

/// The buttons usable on `kind`, as a bit mask (bit `n` for button `n`).
pub fn mask(kind: Kind) -> i32 {
    Quick::ALL
        .iter()
        .filter(|action| availability(kind, **action).is_ok())
        .fold(0, |mask, action| mask | 1 << action.index())
}

/// What to tell the user about a button that is not offered.
pub fn note(language: Language, why: Why) -> &'static str {
    let words = words(language);
    match why {
        Why::Workbook => words.note_workbook,
        Why::Pdf => words.note_pdf,
    }
}

/// The request the button sends on a document of `kind`, in the interface
/// language; `None` where the button is not offered.
pub fn prompt(language: Language, kind: Kind, action: Quick) -> Option<String> {
    availability(kind, action).ok()?;
    let strings = language.strings();
    let words = words(language);
    let join = |parts: &[&str]| parts.join(words.joint);
    let core = match action {
        Quick::Rewrite => words.rewrite,
        Quick::Proofread => words.proofread,
        Quick::Summarize => strings.ai_prompt_summarize,
        Quick::Continue => words.continue_,
        Quick::Translate => words.translate,
    };
    Some(match (kind, action) {
        (Kind::Markdown, _) => match action {
            Quick::Rewrite => strings.ai_prompt_rewrite,
            Quick::Proofread => strings.ai_prompt_proofread,
            Quick::Summarize => strings.ai_prompt_summarize,
            Quick::Continue => strings.ai_prompt_continue,
            Quick::Translate => strings.ai_prompt_translate,
        }
        .to_owned(),
        (Kind::Word, Quick::Summarize) => join(&[core, words.word_read]),
        (Kind::Word, Quick::Continue) => join(&[core, words.word_insert]),
        (Kind::Word, _) => join(&[core, words.word_edit]),
        (Kind::Spreadsheet, Quick::Summarize) => join(&[core, words.sheet_read]),
        (Kind::Spreadsheet, _) => join(&[core, words.sheet_edit]),
        (Kind::Presentation, Quick::Summarize) => join(&[core, words.slides_read]),
        (Kind::Presentation, Quick::Continue) => join(&[core, words.slides_insert]),
        (Kind::Presentation, _) => join(&[core, words.slides_edit]),
        (Kind::Pdf, Quick::Summarize) => join(&[core, words.pdf_read]),
        (Kind::Pdf, _) => join(&[core, words.pdf_translate]),
    })
}

/// The words of the requests other than Markdown's, in one language.
struct Words {
    /// Put between the sentences of a request.
    joint: &'static str,
    // What the action is, without a word about tools or selections.
    rewrite: &'static str,
    proofread: &'static str,
    continue_: &'static str,
    translate: &'static str,
    // How to do it on each kind of document, and on what.
    word_edit: &'static str,
    word_insert: &'static str,
    word_read: &'static str,
    sheet_edit: &'static str,
    sheet_read: &'static str,
    slides_edit: &'static str,
    slides_insert: &'static str,
    slides_read: &'static str,
    pdf_read: &'static str,
    pdf_translate: &'static str,
    // Why a button is dimmed.
    note_workbook: &'static str,
    note_pdf: &'static str,
}

fn words(language: Language) -> &'static Words {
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

static EN: Words = Words {
    joint: " ",
    rewrite: "Rewrite the text to be clearer and read better, keeping its meaning and language.",
    proofread: "Fix spelling, punctuation and grammar mistakes in the text and briefly say what you changed. If there are no mistakes, change nothing.",
    continue_: "Write the next paragraph in the same tone and style as what comes before.",
    translate: "Translate the text into English; if it is already English, translate it into Simplified Chinese.",
    word_edit: "This is a Word document. Work on the text I selected (get_selection gives it; replace it with replace_selection). If nothing is selected, work on the paragraph with the caret: its block number is in the context and in get_selection; read it with read_word and change it with replace_paragraphs.",
    word_insert: "This is a Word document: read the paragraphs before the caret with read_word, then add the new paragraph after the caret's block with insert_paragraphs.",
    word_read: "Read it with read_word, in parts if it is long.",
    sheet_edit: "This is a workbook. Work on the cells I selected (the range is in the context; read them with read_sheet) and write the new texts back into the same cells with write_cells; if no range is selected, use the cell with the cursor. Change text cells only: leave numbers and formulas as they are.",
    sheet_read: "Read it with read_sheet, every sheet that matters.",
    slides_edit: "This is a presentation. Work on the text I selected (replace_selection). If nothing is selected, work on the slide in front, whose number is in the context: read it with read_slides and change its texts with set_slide_text.",
    slides_insert: "This is a presentation: read the slide in front with read_slides, then add the slide that comes next with add_slide.",
    slides_read: "Read it with read_slides; the speaker notes count too.",
    pdf_read: "Read it with read_pdf, in page ranges if it is long.",
    pdf_translate: "A PDF cannot be edited, so give the translation here in the chat: of the text I selected (it is in the context), or if nothing is selected, of the first pages, read with read_pdf.",
    note_workbook: "Continue writing does not apply to a workbook.",
    note_pdf: "A PDF cannot be edited: only summarise and translate work on it.",
};

static ZH_HANS: Words = Words {
    joint: "",
    rewrite: "把文字改写得更清楚、更通顺，保持原意和语言。",
    proofread: "检查文字里的错别字、标点和语法错误并改正，然后简要说明改了什么。没有错就不要改。",
    continue_: "接着写下一段，语气和风格与上文一致。",
    translate: "把文字翻译成简体中文；如果它已经是简体中文，就翻译成英文。",
    word_edit: "这是 Word 文档。处理我选中的文字（用 get_selection 取得，用 replace_selection 替换）。没有选中文字时，处理光标所在的段落：它的块号在上下文和 get_selection 里；用 read_word 读它，用 replace_paragraphs 改它。",
    word_insert: "这是 Word 文档：用 read_word 读光标前面的段落，再用 insert_paragraphs 把新段落插在光标所在块的后面。",
    word_read: "用 read_word 读，太长就分段读。",
    sheet_edit: "这是工作簿。处理我选中的单元格（范围在上下文里，用 read_sheet 读它们），把新文字用 write_cells 写回同样的单元格；没有选中范围时，处理光标所在的单元格。只改文字单元格，数字和公式保持原样。",
    sheet_read: "用 read_sheet 读，要紧的工作表都读。",
    slides_edit: "这是演示文稿。处理我选中的文字（replace_selection）。没有选中文字时，处理当前这一张幻灯片（编号在上下文里）：用 read_slides 读它，用 set_slide_text 改它的文字。",
    slides_insert: "这是演示文稿：用 read_slides 读当前这一张幻灯片，再用 add_slide 加上接下来的一张。",
    slides_read: "用 read_slides 读，演讲者备注也算。",
    pdf_read: "用 read_pdf 读，太长就按页范围读。",
    pdf_translate: "PDF 不能修改，所以译文直接写在对话里：翻译我选中的文字（在上下文里）；没有选中文字时，翻译前几页（用 read_pdf 读）。",
    note_workbook: "续写不适用于工作簿。",
    note_pdf: "PDF 不能修改，只能用总结和翻译。",
};

static ZH_HANT: Words = Words {
    joint: "",
    rewrite: "把文字改寫得更清楚、更通順，保持原意和語言。",
    proofread: "檢查文字裡的錯字、標點和文法錯誤並改正，然後簡要說明改了什麼。沒有錯就不要改。",
    continue_: "接著寫下一段，語氣和風格與上文一致。",
    translate: "把文字翻譯成繁體中文；如果它已經是繁體中文，就翻譯成英文。",
    word_edit: "這是 Word 文件。處理我選取的文字（用 get_selection 取得，用 replace_selection 取代）。沒有選取文字時，處理游標所在的段落：它的區塊編號在上下文和 get_selection 裡；用 read_word 讀它，用 replace_paragraphs 改它。",
    word_insert: "這是 Word 文件：用 read_word 讀游標前面的段落，再用 insert_paragraphs 把新段落插在游標所在區塊的後面。",
    word_read: "用 read_word 讀，太長就分段讀。",
    sheet_edit: "這是活頁簿。處理我選取的儲存格（範圍在上下文裡，用 read_sheet 讀它們），把新文字用 write_cells 寫回同樣的儲存格；沒有選取範圍時，處理游標所在的儲存格。只改文字儲存格，數字和公式保持原樣。",
    sheet_read: "用 read_sheet 讀，重要的工作表都讀。",
    slides_edit: "這是簡報。處理我選取的文字（replace_selection）。沒有選取文字時，處理目前這一張投影片（編號在上下文裡）：用 read_slides 讀它，用 set_slide_text 改它的文字。",
    slides_insert: "這是簡報：用 read_slides 讀目前這一張投影片，再用 add_slide 加上接下來的一張。",
    slides_read: "用 read_slides 讀，講者備忘稿也算。",
    pdf_read: "用 read_pdf 讀，太長就按頁範圍讀。",
    pdf_translate: "PDF 不能修改，所以譯文直接寫在對話裡：翻譯我選取的文字（在上下文裡）；沒有選取文字時，翻譯前幾頁（用 read_pdf 讀）。",
    note_workbook: "續寫不適用於活頁簿。",
    note_pdf: "PDF 不能修改，只能用摘要和翻譯。",
};

static JA: Words = Words {
    joint: "",
    rewrite: "テキストを、意味と言語を保ったまま、より明確で読みやすく書き直してください。",
    proofread: "テキストの誤字、句読点、文法の誤りを直し、何を直したか簡単に説明してください。誤りがなければ変更しないでください。",
    continue_: "前の部分と同じ調子と文体で、続きを一段落書いてください。",
    translate: "テキストを日本語に翻訳してください。すでに日本語なら英語に翻訳してください。",
    word_edit: "これは Word 文書です。私が選択したテキスト（get_selection で取得し、replace_selection で置き換える）を対象にしてください。何も選択されていないときは、カーソルのある段落を対象にします。そのブロック番号はコンテキストと get_selection にあります。read_word で読み、replace_paragraphs で変更してください。",
    word_insert: "これは Word 文書です。read_word でカーソルより前の段落を読み、insert_paragraphs でカーソルのあるブロックの後ろに新しい段落を追加してください。",
    word_read: "read_word で読んでください。長いときは分けて読んでください。",
    sheet_edit: "これはブックです。私が選択したセル（範囲はコンテキストにあります。read_sheet で読む）を対象にし、新しいテキストを write_cells で同じセルに書き戻してください。範囲が選択されていないときは、カーソルのあるセルを対象にします。変更するのは文字のセルだけで、数値と数式はそのままにしてください。",
    sheet_read: "read_sheet で読んでください。重要なシートはすべて読んでください。",
    slides_edit: "これはプレゼンテーションです。私が選択したテキスト（replace_selection）を対象にしてください。何も選択されていないときは、表示中のスライド（番号はコンテキストにあります）を対象にします。read_slides で読み、set_slide_text でそのテキストを変更してください。",
    slides_insert: "これはプレゼンテーションです。read_slides で表示中のスライドを読み、add_slide で次に来るスライドを追加してください。",
    slides_read: "read_slides で読んでください。発表者ノートも含みます。",
    pdf_read: "read_pdf で読んでください。長いときはページ範囲に分けて読んでください。",
    pdf_translate: "PDF は編集できないので、訳文はこのチャットに書いてください。対象は私が選択したテキスト（コンテキストにあります）で、何も選択されていないときは read_pdf で読んだ最初の数ページです。",
    note_workbook: "続きを書くはブックには使えません。",
    note_pdf: "PDF は編集できません。要約と翻訳だけ使えます。",
};

static FR: Words = Words {
    joint: " ",
    rewrite: "Réécris le texte pour qu’il soit plus clair et plus fluide, en gardant son sens et sa langue.",
    proofread: "Corrige les fautes d’orthographe, de ponctuation et de grammaire du texte et indique brièvement ce que tu as changé. S’il n’y a pas de faute, ne change rien.",
    continue_: "Écris le paragraphe suivant dans le même ton et le même style que ce qui précède.",
    translate: "Traduis le texte en français ; s’il est déjà en français, traduis-le en anglais.",
    word_edit: "C’est un document Word. Travaille sur le texte que j’ai sélectionné (get_selection le donne ; remplace-le avec replace_selection). Si rien n’est sélectionné, travaille sur le paragraphe où se trouve le curseur : son numéro de bloc est dans le contexte et dans get_selection ; lis-le avec read_word et modifie-le avec replace_paragraphs.",
    word_insert: "C’est un document Word : lis les paragraphes avant le curseur avec read_word, puis ajoute le nouveau paragraphe après le bloc du curseur avec insert_paragraphs.",
    word_read: "Lis-le avec read_word, par parties s’il est long.",
    sheet_edit: "C’est un classeur. Travaille sur les cellules que j’ai sélectionnées (la plage est dans le contexte ; lis-les avec read_sheet) et réécris les nouveaux textes dans les mêmes cellules avec write_cells ; si aucune plage n’est sélectionnée, prends la cellule du curseur. Ne change que les cellules de texte : laisse les nombres et les formules tels quels.",
    sheet_read: "Lis-le avec read_sheet, toutes les feuilles qui comptent.",
    slides_edit: "C’est une présentation. Travaille sur le texte que j’ai sélectionné (replace_selection). Si rien n’est sélectionné, travaille sur la diapositive affichée, dont le numéro est dans le contexte : lis-la avec read_slides et modifie ses textes avec set_slide_text.",
    slides_insert: "C’est une présentation : lis la diapositive affichée avec read_slides, puis ajoute la diapositive suivante avec add_slide.",
    slides_read: "Lis-la avec read_slides ; les notes du présentateur comptent aussi.",
    pdf_read: "Lis-le avec read_pdf, par plages de pages s’il est long.",
    pdf_translate: "Un PDF ne peut pas être modifié : donne donc la traduction ici, dans la conversation, du texte que j’ai sélectionné (il est dans le contexte) ou, si rien n’est sélectionné, des premières pages, lues avec read_pdf.",
    note_workbook: "« Continuer » ne s’applique pas à un classeur.",
    note_pdf: "Un PDF ne peut pas être modifié : seuls résumer et traduire fonctionnent.",
};

static DE: Words = Words {
    joint: " ",
    rewrite: "Formuliere den Text klarer und flüssiger, behalte Bedeutung und Sprache bei.",
    proofread: "Korrigiere Rechtschreib-, Zeichensetzungs- und Grammatikfehler im Text und sag kurz, was du geändert hast. Ohne Fehler ändere nichts.",
    continue_: "Schreibe den nächsten Absatz im gleichen Ton und Stil wie das Vorherige.",
    translate: "Übersetze den Text ins Deutsche; ist er schon Deutsch, ins Englische.",
    word_edit: "Das ist ein Word-Dokument. Arbeite mit dem Text, den ich markiert habe (get_selection liefert ihn; ersetze ihn mit replace_selection). Ist nichts markiert, arbeite mit dem Absatz an der Einfügemarke: Seine Blocknummer steht im Kontext und in get_selection; lies ihn mit read_word und ändere ihn mit replace_paragraphs.",
    word_insert: "Das ist ein Word-Dokument: Lies die Absätze vor der Einfügemarke mit read_word und füge den neuen Absatz mit insert_paragraphs nach dem Block der Einfügemarke ein.",
    word_read: "Lies es mit read_word, bei Länge in Teilen.",
    sheet_edit: "Das ist eine Arbeitsmappe. Arbeite mit den Zellen, die ich markiert habe (der Bereich steht im Kontext; lies sie mit read_sheet), und schreibe die neuen Texte mit write_cells in dieselben Zellen zurück; ist kein Bereich markiert, nimm die Zelle mit dem Cursor. Ändere nur Textzellen: Zahlen und Formeln bleiben, wie sie sind.",
    sheet_read: "Lies sie mit read_sheet, alle Blätter, auf die es ankommt.",
    slides_edit: "Das ist eine Präsentation. Arbeite mit dem Text, den ich markiert habe (replace_selection). Ist nichts markiert, arbeite mit der angezeigten Folie, deren Nummer im Kontext steht: Lies sie mit read_slides und ändere ihre Texte mit set_slide_text.",
    slides_insert: "Das ist eine Präsentation: Lies die angezeigte Folie mit read_slides und füge mit add_slide die nächste Folie hinzu.",
    slides_read: "Lies sie mit read_slides; die Sprechernotizen zählen mit.",
    pdf_read: "Lies es mit read_pdf, bei Länge in Seitenbereichen.",
    pdf_translate: "Ein PDF lässt sich nicht ändern, gib die Übersetzung also hier im Chat aus: vom markierten Text (er steht im Kontext) oder, wenn nichts markiert ist, von den ersten Seiten, gelesen mit read_pdf.",
    note_workbook: "Weiterschreiben gilt nicht für eine Arbeitsmappe.",
    note_pdf: "Ein PDF lässt sich nicht ändern: Nur Zusammenfassen und Übersetzen gehen.",
};

static ES: Words = Words {
    joint: " ",
    rewrite: "Reescribe el texto para que sea más claro y fluido, manteniendo su sentido y su idioma.",
    proofread: "Corrige la ortografía, la puntuación y la gramática del texto y di brevemente qué cambiaste. Si no hay errores, no cambies nada.",
    continue_: "Escribe el párrafo siguiente con el mismo tono y estilo que lo anterior.",
    translate: "Traduce el texto al español; si ya está en español, tradúcelo al inglés.",
    word_edit: "Es un documento de Word. Trabaja con el texto que seleccioné (get_selection lo da; reemplázalo con replace_selection). Si no hay nada seleccionado, trabaja con el párrafo donde está el cursor: su número de bloque está en el contexto y en get_selection; léelo con read_word y cámbialo con replace_paragraphs.",
    word_insert: "Es un documento de Word: lee los párrafos anteriores al cursor con read_word y añade el nuevo párrafo después del bloque del cursor con insert_paragraphs.",
    word_read: "Léelo con read_word, por partes si es largo.",
    sheet_edit: "Es un libro. Trabaja con las celdas que seleccioné (el rango está en el contexto; léelas con read_sheet) y escribe los textos nuevos en las mismas celdas con write_cells; si no hay rango seleccionado, usa la celda del cursor. Cambia solo celdas de texto: deja los números y las fórmulas como están.",
    sheet_read: "Léelo con read_sheet, todas las hojas que importen.",
    slides_edit: "Es una presentación. Trabaja con el texto que seleccioné (replace_selection). Si no hay nada seleccionado, trabaja con la diapositiva a la vista, cuyo número está en el contexto: léela con read_slides y cambia sus textos con set_slide_text.",
    slides_insert: "Es una presentación: lee la diapositiva a la vista con read_slides y añade la diapositiva siguiente con add_slide.",
    slides_read: "Léela con read_slides; las notas del orador también cuentan.",
    pdf_read: "Léelo con read_pdf, por rangos de páginas si es largo.",
    pdf_translate: "Un PDF no se puede modificar, así que da la traducción aquí, en el chat: del texto que seleccioné (está en el contexto) o, si no hay nada seleccionado, de las primeras páginas, leídas con read_pdf.",
    note_workbook: "Continuar escribiendo no se aplica a un libro.",
    note_pdf: "Un PDF no se puede modificar: solo funcionan resumir y traducir.",
};

static KO: Words = Words {
    joint: " ",
    rewrite: "텍스트를 의미와 언어는 그대로 두고 더 명확하고 자연스럽게 다시 써 주세요.",
    proofread: "텍스트의 맞춤법, 문장 부호, 문법 오류를 고치고 무엇을 고쳤는지 짧게 알려 주세요. 오류가 없으면 바꾸지 마세요.",
    continue_: "앞부분과 같은 어조와 문체로 다음 문단을 써 주세요.",
    translate: "텍스트를 한국어로 번역해 주세요. 이미 한국어라면 영어로 번역해 주세요.",
    word_edit: "이것은 Word 문서입니다. 제가 선택한 텍스트(get_selection으로 얻고 replace_selection으로 바꿉니다)를 대상으로 하세요. 선택한 것이 없으면 커서가 있는 문단을 대상으로 합니다. 그 블록 번호는 컨텍스트와 get_selection에 있습니다. read_word로 읽고 replace_paragraphs로 바꾸세요.",
    word_insert: "이것은 Word 문서입니다. read_word로 커서 앞의 문단을 읽고, insert_paragraphs로 커서가 있는 블록 뒤에 새 문단을 넣어 주세요.",
    word_read: "read_word로 읽으세요. 길면 나누어 읽으세요.",
    sheet_edit: "이것은 통합 문서입니다. 제가 선택한 셀(범위는 컨텍스트에 있으며 read_sheet로 읽습니다)을 대상으로 하고, 새 텍스트를 write_cells로 같은 셀에 다시 쓰세요. 선택한 범위가 없으면 커서가 있는 셀을 사용하세요. 텍스트 셀만 바꾸고 숫자와 수식은 그대로 두세요.",
    sheet_read: "read_sheet로 읽으세요. 중요한 시트는 모두 읽으세요.",
    slides_edit: "이것은 프레젠테이션입니다. 제가 선택한 텍스트(replace_selection)를 대상으로 하세요. 선택한 것이 없으면 현재 슬라이드(번호는 컨텍스트에 있음)를 대상으로 합니다. read_slides로 읽고 set_slide_text로 텍스트를 바꾸세요.",
    slides_insert: "이것은 프레젠테이션입니다. read_slides로 현재 슬라이드를 읽고 add_slide로 다음에 올 슬라이드를 추가하세요.",
    slides_read: "read_slides로 읽으세요. 발표자 노트도 포함됩니다.",
    pdf_read: "read_pdf로 읽으세요. 길면 페이지 범위로 나누어 읽으세요.",
    pdf_translate: "PDF는 편집할 수 없으므로 번역문은 이 채팅에 써 주세요. 대상은 제가 선택한 텍스트(컨텍스트에 있음)이고, 선택한 것이 없으면 read_pdf로 읽은 앞쪽 몇 페이지입니다.",
    note_workbook: "이어 쓰기는 통합 문서에는 쓸 수 없습니다.",
    note_pdf: "PDF는 편집할 수 없습니다. 요약과 번역만 쓸 수 있습니다.",
};

#[cfg(test)]
mod tests {
    use super::*;

    /// The words of `text` that look like tool names: lower-case words with
    /// an underscore.
    fn tool_words(text: &str) -> Vec<String> {
        text.split(|c: char| !(c.is_ascii_lowercase() || c == '_'))
            .filter(|word| word.contains('_') && !word.starts_with('_') && !word.ends_with('_'))
            .map(str::to_owned)
            .collect()
    }

    /// The mistake this module exists to prevent: a request that tells the
    /// model to use a tool the kind of document in front does not accept.
    #[test]
    fn a_request_names_only_tools_its_kind_accepts() {
        let mut checked = 0;
        for language in Language::ALL {
            for kind in Kind::ALL {
                for action in Quick::ALL {
                    let Some(text) = prompt(language, *kind, action) else {
                        assert!(availability(*kind, action).is_err());
                        continue;
                    };
                    assert!(!text.trim().is_empty());
                    for name in tool_words(&text) {
                        let tool = aster_tools::find(&name).unwrap_or_else(|| {
                            panic!(
                                "{language:?} {kind:?} {action:?} names {name}, which is no tool"
                            )
                        });
                        assert!(
                            tool.kinds.is_empty() || tool.serves(*kind),
                            "{language:?} {kind:?} {action:?} names {name}, which does not serve {kind:?}"
                        );
                    }
                    checked += 1;
                }
            }
        }
        // Eight languages, five kinds, five actions, less the dimmed ones.
        assert_eq!(checked, 8 * (5 * 5 - 1 - 3));
    }

    /// Each request also names the tool that reads or edits that kind, so a
    /// model does not have to guess.
    #[test]
    fn a_request_names_the_tools_of_its_kind() {
        let wants: &[(Kind, Quick, &str)] = &[
            (Kind::Word, Quick::Rewrite, "replace_selection"),
            (Kind::Word, Quick::Rewrite, "replace_paragraphs"),
            (Kind::Word, Quick::Proofread, "read_word"),
            (Kind::Word, Quick::Summarize, "read_word"),
            (Kind::Word, Quick::Continue, "insert_paragraphs"),
            (Kind::Word, Quick::Translate, "replace_paragraphs"),
            (Kind::Spreadsheet, Quick::Rewrite, "write_cells"),
            (Kind::Spreadsheet, Quick::Proofread, "read_sheet"),
            (Kind::Spreadsheet, Quick::Summarize, "read_sheet"),
            (Kind::Spreadsheet, Quick::Translate, "write_cells"),
            (Kind::Presentation, Quick::Rewrite, "set_slide_text"),
            (Kind::Presentation, Quick::Proofread, "read_slides"),
            (Kind::Presentation, Quick::Summarize, "read_slides"),
            (Kind::Presentation, Quick::Continue, "add_slide"),
            (Kind::Presentation, Quick::Translate, "set_slide_text"),
            (Kind::Pdf, Quick::Summarize, "read_pdf"),
            (Kind::Pdf, Quick::Translate, "read_pdf"),
            (Kind::Markdown, Quick::Continue, "insert_text"),
            (Kind::Markdown, Quick::Translate, "replace_selection"),
        ];
        for language in Language::ALL {
            for (kind, action, tool) in wants {
                let text = prompt(language, *kind, *action).unwrap();
                assert!(
                    text.contains(tool),
                    "{language:?} {kind:?} {action:?} lacks {tool}"
                );
            }
        }
    }

    #[test]
    fn which_buttons_are_offered_on_which_kind() {
        let on = |kind| -> Vec<bool> {
            Quick::ALL
                .iter()
                .map(|action| availability(kind, *action).is_ok())
                .collect()
        };
        // rewrite, proofread, summarise, continue, translate
        assert_eq!(on(Kind::Markdown), [true; 5]);
        assert_eq!(on(Kind::Word), [true; 5]);
        assert_eq!(on(Kind::Presentation), [true; 5]);
        assert_eq!(on(Kind::Spreadsheet), [true, true, true, false, true]);
        assert_eq!(on(Kind::Pdf), [false, false, true, false, true]);
        assert_eq!(
            availability(Kind::Spreadsheet, Quick::Continue),
            Err(Why::Workbook)
        );
        assert_eq!(availability(Kind::Pdf, Quick::Rewrite), Err(Why::Pdf));
        assert_eq!(mask(Kind::Markdown), 0b11111);
        assert_eq!(mask(Kind::Spreadsheet), 0b10111);
        assert_eq!(mask(Kind::Pdf), 0b10100);
        assert_eq!(Quick::from_index(4), Some(Quick::Translate));
        assert_eq!(Quick::from_index(5), None);
        assert_eq!(Quick::from_index(-1), None);
        for language in Language::ALL {
            assert!(!note(language, Why::Workbook).is_empty());
            assert!(!note(language, Why::Pdf).is_empty());
        }
    }

    /// Where a request says what to do without a selection, it says it in
    /// every language: the places the tools give are in the text.
    #[test]
    fn every_text_is_there_and_sentences_are_not_run_together() {
        for language in Language::ALL {
            let w = words(language);
            for text in [
                w.rewrite,
                w.proofread,
                w.continue_,
                w.translate,
                w.word_edit,
                w.word_insert,
                w.word_read,
                w.sheet_edit,
                w.sheet_read,
                w.slides_edit,
                w.slides_insert,
                w.slides_read,
                w.pdf_read,
                w.pdf_translate,
                w.note_workbook,
                w.note_pdf,
            ] {
                assert!(text.trim().len() > 8, "{language:?}");
                assert!(!text.starts_with(' ') && !text.ends_with(' '));
            }
        }
    }
}
