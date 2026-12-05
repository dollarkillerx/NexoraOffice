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
    /// A PDF is read, not edited.
    Pdf,
}

/// Whether the quick action applies to documents of `kind`.
pub fn availability(kind: Kind, action: Quick) -> Result<(), Why> {
    match (kind, action) {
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
        Why::Pdf => words.note_pdf,
    }
}

/// What the buttons say on `kind`: a workbook has its own five (summarize
/// the data, explain a formula, chart the selection, tidy the formats, find
/// the outliers), in the order of the panel; the other kinds keep the
/// generic words, which the panel has.
pub fn labels(language: Language, kind: Kind) -> Option<[&'static str; 5]> {
    (kind == Kind::Spreadsheet).then(|| words(language).sheet_labels)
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
        (Kind::Spreadsheet, _) => words.sheet_requests[action.index()].to_owned(),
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
    // A workbook has five requests of its own, one for each button, and the
    // short names the buttons wear there.
    sheet_labels: [&'static str; 5],
    sheet_requests: [&'static str; 5],
    slides_edit: &'static str,
    slides_insert: &'static str,
    slides_read: &'static str,
    pdf_read: &'static str,
    pdf_translate: &'static str,
    // Why a button is dimmed.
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
    slides_edit: "This is a presentation. Work on the text I selected (replace_selection). If nothing is selected, work on the slide in front, whose number is in the context: read it with read_slides and change its texts with set_slide_text.",
    slides_insert: "This is a presentation: read the slide in front with read_slides, then add the slide that comes next with add_slide.",
    slides_read: "Read it with read_slides; the speaker notes count too.",
    pdf_read: "Read it with read_pdf, in page ranges if it is long.",
    pdf_translate: "A PDF cannot be edited, so give the translation here in the chat: of the text I selected (it is in the context), or if nothing is selected, of the first pages, read with read_pdf.",
    sheet_labels: [
        "Summarize data",
        "Explain formula",
        "Chart",
        "Tidy up",
        "Outliers",
    ],
    sheet_requests: [
        "This is a workbook. Summarize this data: read the cells I selected (the range is in the context) with read_sheet, or the used part of the sheet if nothing is selected. Say what the table holds, the totals and ranges that matter, and anything odd. Change nothing.",
        "This is a workbook. Explain in plain words the formula of the cell with the cursor (its address is in the context): read it with read_sheet (the formulas are listed apart), follow the cells it refers to, and say step by step what it computes. Change nothing.",
        "This is a workbook. Make a chart of the cells I selected (the range is in the context; read them with read_sheet), or of the block of data around the cursor if nothing is selected: pick the kind that fits the data and insert it with edit_chart (the data with its header row and first column, a title, a place beside the data).",
        "This is a workbook. Tidy the formatting of the data on the sheet in front: read it with read_sheet (include formats), then with format_cells make the header row bold with a fill, give each column the number format that fits (dates, amounts, percentages) and autofit the columns, and freeze the header row with edit_sheet. Leave the values and formulas as they are.",
        "This is a workbook. Find the outliers among the numbers I selected (the range is in the context), or in the first column of numbers of the data if nothing is selected: read them with read_sheet, say which values stand out and why, and mark them with conditional_format (for example the top and bottom values, or values above or below the average). Do not change the values.",
    ],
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
    slides_edit: "这是演示文稿。处理我选中的文字（replace_selection）。没有选中文字时，处理当前这一张幻灯片（编号在上下文里）：用 read_slides 读它，用 set_slide_text 改它的文字。",
    slides_insert: "这是演示文稿：用 read_slides 读当前这一张幻灯片，再用 add_slide 加上接下来的一张。",
    slides_read: "用 read_slides 读，演讲者备注也算。",
    pdf_read: "用 read_pdf 读，太长就按页范围读。",
    pdf_translate: "PDF 不能修改，所以译文直接写在对话里：翻译我选中的文字（在上下文里）；没有选中文字时，翻译前几页（用 read_pdf 读）。",
    sheet_labels: ["总结数据", "解释公式", "建图表", "整理格式", "找异常值"],
    sheet_requests: [
        "这是工作簿。总结这些数据：用 read_sheet 读我选中的单元格（范围在上下文里），没有选中范围时读工作表已用的部分。说明表里是什么、要紧的合计和范围，以及不寻常的地方。不要改任何内容。",
        "这是工作簿。用通俗的话解释光标所在单元格的公式（地址在上下文里）：用 read_sheet 读它（公式单独列出），顺着它引用的单元格看下去，一步一步说明它算什么。不要改任何内容。",
        "这是工作簿。为我选中的单元格建一个图表（范围在上下文里，用 read_sheet 读它们）；没有选中范围时，用光标周围的一块数据：选适合这些数据的图表类型，用 edit_chart 插入（数据连同标题行和第一列，加标题，放在数据旁边）。",
        "这是工作簿。整理当前工作表上数据的格式：先用 read_sheet 读（带上 formats），再用 format_cells 把标题行设为加粗并加填充色，给每一列设合适的数字格式（日期、金额、百分比）并自动调整列宽，最后用 edit_sheet 冻结标题行。值和公式保持原样。",
        "这是工作簿。找出我选中的数字里的异常值（范围在上下文里；没有选中范围时看数据里第一列数字）：用 read_sheet 读它们，说明哪些值突出以及原因，并用 conditional_format 标出来（例如最大和最小的值，或高于、低于平均值的值）。不要改动这些值。",
    ],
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
    slides_edit: "這是簡報。處理我選取的文字（replace_selection）。沒有選取文字時，處理目前這一張投影片（編號在上下文裡）：用 read_slides 讀它，用 set_slide_text 改它的文字。",
    slides_insert: "這是簡報：用 read_slides 讀目前這一張投影片，再用 add_slide 加上接下來的一張。",
    slides_read: "用 read_slides 讀，講者備忘稿也算。",
    pdf_read: "用 read_pdf 讀，太長就按頁範圍讀。",
    pdf_translate: "PDF 不能修改，所以譯文直接寫在對話裡：翻譯我選取的文字（在上下文裡）；沒有選取文字時，翻譯前幾頁（用 read_pdf 讀）。",
    sheet_labels: ["總結資料", "解釋公式", "建圖表", "整理格式", "找異常值"],
    sheet_requests: [
        "這是活頁簿。總結這些資料：用 read_sheet 讀我選取的儲存格（範圍在上下文裡），沒有選取範圍時讀工作表已使用的部分。說明表裡是什麼、重要的合計和範圍，以及不尋常的地方。不要更動任何內容。",
        "這是活頁簿。用淺顯的話解釋游標所在儲存格的公式（位址在上下文裡）：用 read_sheet 讀它（公式另外列出），順著它參照的儲存格看下去，一步一步說明它計算什麼。不要更動任何內容。",
        "這是活頁簿。為我選取的儲存格建立圖表（範圍在上下文裡，用 read_sheet 讀它們）；沒有選取範圍時，用游標周圍的一塊資料：選適合這些資料的圖表類型，用 edit_chart 插入（資料連同標題列和第一欄，加標題，放在資料旁邊）。",
        "這是活頁簿。整理目前工作表上資料的格式：先用 read_sheet 讀（帶上 formats），再用 format_cells 把標題列設為粗體並加填滿色，為每一欄設合適的數字格式（日期、金額、百分比）並自動調整欄寬，最後用 edit_sheet 凍結標題列。值和公式保持原樣。",
        "這是活頁簿。找出我選取的數字裡的異常值（範圍在上下文裡；沒有選取範圍時看資料裡第一欄數字）：用 read_sheet 讀它們，說明哪些值突出以及原因，並用 conditional_format 標出來（例如最大和最小的值，或高於、低於平均值的值）。不要更動這些值。",
    ],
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
    slides_edit: "これはプレゼンテーションです。私が選択したテキスト（replace_selection）を対象にしてください。何も選択されていないときは、表示中のスライド（番号はコンテキストにあります）を対象にします。read_slides で読み、set_slide_text でそのテキストを変更してください。",
    slides_insert: "これはプレゼンテーションです。read_slides で表示中のスライドを読み、add_slide で次に来るスライドを追加してください。",
    slides_read: "read_slides で読んでください。発表者ノートも含みます。",
    pdf_read: "read_pdf で読んでください。長いときはページ範囲に分けて読んでください。",
    pdf_translate: "PDF は編集できないので、訳文はこのチャットに書いてください。対象は私が選択したテキスト（コンテキストにあります）で、何も選択されていないときは read_pdf で読んだ最初の数ページです。",
    sheet_labels: [
        "データ要約",
        "数式の説明",
        "グラフ作成",
        "書式を整える",
        "外れ値",
    ],
    sheet_requests: [
        "これはブックです。このデータを要約してください。選択したセル（範囲はコンテキストにあります）を read_sheet で読み、何も選択していなければシートの使用範囲を読みます。表の内容、重要な合計や範囲、不自然な点を説明してください。何も変更しないでください。",
        "これはブックです。カーソルのあるセルの数式（アドレスはコンテキストにあります）をやさしい言葉で説明してください。read_sheet で読み（数式は別に一覧されます）、参照先のセルをたどって、何を計算しているか順を追って説明します。何も変更しないでください。",
        "これはブックです。選択したセル（範囲はコンテキストにあり、read_sheet で読みます）、何も選択していなければカーソル周りのデータのまとまりからグラフを作ってください。データに合う種類を選び、edit_chart で挿入します（見出し行と最初の列を含むデータ、タイトル、データの隣の場所）。",
        "これはブックです。手前のシートのデータの書式を整えてください。read_sheet で読み（formats を含めます）、format_cells で見出し行を太字にして塗りつぶし、各列に合う表示形式（日付、金額、パーセント）を設定して列幅を自動調整し、edit_sheet で見出し行を固定します。値と数式はそのままにしてください。",
        "これはブックです。選択した数値（範囲はコンテキストにあります。何も選択していなければデータの最初の数値列）から外れ値を見つけてください。read_sheet で読み、どの値がなぜ目立つかを説明し、conditional_format で印を付けます（たとえば上位と下位の値、平均より上または下の値）。値は変更しないでください。",
    ],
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
    slides_edit: "C’est une présentation. Travaille sur le texte que j’ai sélectionné (replace_selection). Si rien n’est sélectionné, travaille sur la diapositive affichée, dont le numéro est dans le contexte : lis-la avec read_slides et modifie ses textes avec set_slide_text.",
    slides_insert: "C’est une présentation : lis la diapositive affichée avec read_slides, puis ajoute la diapositive suivante avec add_slide.",
    slides_read: "Lis-la avec read_slides ; les notes du présentateur comptent aussi.",
    pdf_read: "Lis-le avec read_pdf, par plages de pages s’il est long.",
    pdf_translate: "Un PDF ne peut pas être modifié : donne donc la traduction ici, dans la conversation, du texte que j’ai sélectionné (il est dans le contexte) ou, si rien n’est sélectionné, des premières pages, lues avec read_pdf.",
    sheet_labels: [
        "Résumer",
        "Expliquer",
        "Graphique",
        "Mise en forme",
        "Anomalies",
    ],
    sheet_requests: [
        "Ceci est un classeur. Résume ces données : lis avec read_sheet les cellules que j'ai sélectionnées (la plage est dans le contexte), ou la partie utilisée de la feuille si rien n'est sélectionné. Dis ce que contient le tableau, les totaux et plages qui comptent, et tout ce qui est étrange. Ne change rien.",
        "Ceci est un classeur. Explique en mots simples la formule de la cellule du curseur (son adresse est dans le contexte) : lis-la avec read_sheet (les formules sont listées à part), suis les cellules qu'elle cite et dis étape par étape ce qu'elle calcule. Ne change rien.",
        "Ceci est un classeur. Fais un graphique des cellules que j'ai sélectionnées (la plage est dans le contexte ; lis-les avec read_sheet), ou du bloc de données autour du curseur si rien n'est sélectionné : choisis le type qui convient aux données et insère-le avec edit_chart (les données avec leur ligne d'en-tête et leur première colonne, un titre, un emplacement à côté des données).",
        "Ceci est un classeur. Mets en forme les données de la feuille au premier plan : lis-les avec read_sheet (avec formats), puis avec format_cells mets la ligne d'en-tête en gras avec un remplissage, donne à chaque colonne le format de nombre qui convient (dates, montants, pourcentages) et ajuste les largeurs de colonne, et fige la ligne d'en-tête avec edit_sheet. Laisse les valeurs et les formules telles quelles.",
        "Ceci est un classeur. Trouve les valeurs aberrantes parmi les nombres que j'ai sélectionnés (la plage est dans le contexte), ou dans la première colonne de nombres des données si rien n'est sélectionné : lis-les avec read_sheet, dis quelles valeurs ressortent et pourquoi, et marque-les avec conditional_format (par exemple les valeurs les plus hautes et les plus basses, ou au-dessus ou au-dessous de la moyenne). Ne change pas les valeurs.",
    ],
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
    slides_edit: "Das ist eine Präsentation. Arbeite mit dem Text, den ich markiert habe (replace_selection). Ist nichts markiert, arbeite mit der angezeigten Folie, deren Nummer im Kontext steht: Lies sie mit read_slides und ändere ihre Texte mit set_slide_text.",
    slides_insert: "Das ist eine Präsentation: Lies die angezeigte Folie mit read_slides und füge mit add_slide die nächste Folie hinzu.",
    slides_read: "Lies sie mit read_slides; die Sprechernotizen zählen mit.",
    pdf_read: "Lies es mit read_pdf, bei Länge in Seitenbereichen.",
    pdf_translate: "Ein PDF lässt sich nicht ändern, gib die Übersetzung also hier im Chat aus: vom markierten Text (er steht im Kontext) oder, wenn nichts markiert ist, von den ersten Seiten, gelesen mit read_pdf.",
    sheet_labels: [
        "Zusammenfassen",
        "Formel erklären",
        "Diagramm",
        "Formatieren",
        "Ausreißer",
    ],
    sheet_requests: [
        "Das ist eine Arbeitsmappe. Fasse diese Daten zusammen: Lies die Zellen, die ich markiert habe (der Bereich steht im Kontext), mit read_sheet, oder den benutzten Teil des Blatts, wenn nichts markiert ist. Sage, was die Tabelle enthält, welche Summen und Bereiche wichtig sind und was auffällt. Ändere nichts.",
        "Das ist eine Arbeitsmappe. Erkläre in einfachen Worten die Formel der Zelle mit dem Cursor (ihre Adresse steht im Kontext): Lies sie mit read_sheet (die Formeln stehen gesondert), folge den Zellen, auf die sie sich bezieht, und sage Schritt für Schritt, was sie berechnet. Ändere nichts.",
        "Das ist eine Arbeitsmappe. Mache ein Diagramm aus den Zellen, die ich markiert habe (der Bereich steht im Kontext; lies sie mit read_sheet), oder aus dem Datenblock um den Cursor, wenn nichts markiert ist: Wähle die Art, die zu den Daten passt, und füge es mit edit_chart ein (die Daten mit Kopfzeile und erster Spalte, ein Titel, ein Platz neben den Daten).",
        "Das ist eine Arbeitsmappe. Bringe die Formatierung der Daten auf dem vorderen Blatt in Ordnung: Lies sie mit read_sheet (mit formats), mache dann mit format_cells die Kopfzeile fett mit Füllung, gib jeder Spalte das passende Zahlenformat (Datum, Beträge, Prozent), passe die Spaltenbreiten an und fixiere die Kopfzeile mit edit_sheet. Lasse Werte und Formeln, wie sie sind.",
        "Das ist eine Arbeitsmappe. Finde die Ausreißer unter den Zahlen, die ich markiert habe (der Bereich steht im Kontext), oder in der ersten Zahlenspalte der Daten, wenn nichts markiert ist: Lies sie mit read_sheet, sage, welche Werte auffallen und warum, und markiere sie mit conditional_format (zum Beispiel die höchsten und niedrigsten Werte oder Werte über oder unter dem Durchschnitt). Ändere die Werte nicht.",
    ],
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
    slides_edit: "Es una presentación. Trabaja con el texto que seleccioné (replace_selection). Si no hay nada seleccionado, trabaja con la diapositiva a la vista, cuyo número está en el contexto: léela con read_slides y cambia sus textos con set_slide_text.",
    slides_insert: "Es una presentación: lee la diapositiva a la vista con read_slides y añade la diapositiva siguiente con add_slide.",
    slides_read: "Léela con read_slides; las notas del orador también cuentan.",
    pdf_read: "Léelo con read_pdf, por rangos de páginas si es largo.",
    pdf_translate: "Un PDF no se puede modificar, así que da la traducción aquí, en el chat: del texto que seleccioné (está en el contexto) o, si no hay nada seleccionado, de las primeras páginas, leídas con read_pdf.",
    sheet_labels: [
        "Resumir datos",
        "Explicar fórmula",
        "Gráfico",
        "Dar formato",
        "Atípicos",
    ],
    sheet_requests: [
        "Esto es un libro. Resume estos datos: lee con read_sheet las celdas que seleccioné (el rango está en el contexto), o la parte usada de la hoja si no hay nada seleccionado. Di qué contiene la tabla, los totales y rangos que importan y lo que resulte raro. No cambies nada.",
        "Esto es un libro. Explica con palabras sencillas la fórmula de la celda del cursor (su dirección está en el contexto): léela con read_sheet (las fórmulas se listan aparte), sigue las celdas a las que se refiere y di paso a paso qué calcula. No cambies nada.",
        "Esto es un libro. Haz un gráfico de las celdas que seleccioné (el rango está en el contexto; léelas con read_sheet), o del bloque de datos alrededor del cursor si no hay nada seleccionado: elige el tipo que encaje con los datos e insértalo con edit_chart (los datos con su fila de encabezado y su primera columna, un título, un lugar junto a los datos).",
        "Esto es un libro. Ordena el formato de los datos de la hoja al frente: léelos con read_sheet (con formats), luego con format_cells pon el encabezado en negrita con relleno, da a cada columna el formato de número que le corresponda (fechas, importes, porcentajes) y ajusta el ancho de las columnas, e inmoviliza la fila de encabezado con edit_sheet. Deja los valores y las fórmulas como están.",
        "Esto es un libro. Encuentra los valores atípicos entre los números que seleccioné (el rango está en el contexto), o en la primera columna de números de los datos si no hay nada seleccionado: léelos con read_sheet, di cuáles destacan y por qué, y márcalos con conditional_format (por ejemplo los valores más altos y más bajos, o los que están por encima o por debajo del promedio). No cambies los valores.",
    ],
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
    slides_edit: "이것은 프레젠테이션입니다. 제가 선택한 텍스트(replace_selection)를 대상으로 하세요. 선택한 것이 없으면 현재 슬라이드(번호는 컨텍스트에 있음)를 대상으로 합니다. read_slides로 읽고 set_slide_text로 텍스트를 바꾸세요.",
    slides_insert: "이것은 프레젠테이션입니다. read_slides로 현재 슬라이드를 읽고 add_slide로 다음에 올 슬라이드를 추가하세요.",
    slides_read: "read_slides로 읽으세요. 발표자 노트도 포함됩니다.",
    pdf_read: "read_pdf로 읽으세요. 길면 페이지 범위로 나누어 읽으세요.",
    pdf_translate: "PDF는 편집할 수 없으므로 번역문은 이 채팅에 써 주세요. 대상은 제가 선택한 텍스트(컨텍스트에 있음)이고, 선택한 것이 없으면 read_pdf로 읽은 앞쪽 몇 페이지입니다.",
    sheet_labels: [
        "데이터 요약",
        "수식 설명",
        "차트 만들기",
        "서식 정리",
        "이상값",
    ],
    sheet_requests: [
        "이것은 통합 문서입니다. 이 데이터를 요약하세요. 제가 선택한 셀(범위는 컨텍스트에 있음)을 read_sheet로 읽고, 선택한 것이 없으면 시트의 사용된 부분을 읽으세요. 표에 무엇이 있는지, 중요한 합계와 범위, 이상한 점을 설명하세요. 아무것도 바꾸지 마세요.",
        "이것은 통합 문서입니다. 커서가 있는 셀의 수식(주소는 컨텍스트에 있음)을 쉬운 말로 설명하세요. read_sheet로 읽고(수식은 따로 나열됩니다) 참조하는 셀을 따라가며 무엇을 계산하는지 단계별로 설명하세요. 아무것도 바꾸지 마세요.",
        "이것은 통합 문서입니다. 제가 선택한 셀(범위는 컨텍스트에 있으며 read_sheet로 읽음), 선택한 것이 없으면 커서 주변의 데이터 덩어리로 차트를 만드세요. 데이터에 맞는 종류를 골라 edit_chart로 삽입하세요(머리글 행과 첫 열을 포함한 데이터, 제목, 데이터 옆 위치).",
        "이것은 통합 문서입니다. 현재 시트 데이터의 서식을 정리하세요. read_sheet로 읽고(formats 포함), format_cells로 머리글 행을 굵게 하고 채우기를 넣고, 각 열에 맞는 표시 형식(날짜, 금액, 백분율)을 정하고 열 너비를 자동 맞춤한 다음, edit_sheet로 머리글 행을 고정하세요. 값과 수식은 그대로 두세요.",
        "이것은 통합 문서입니다. 제가 선택한 숫자(범위는 컨텍스트에 있음, 선택한 것이 없으면 데이터의 첫 숫자 열)에서 이상값을 찾으세요. read_sheet로 읽고 어떤 값이 왜 눈에 띄는지 설명한 뒤 conditional_format으로 표시하세요(예: 상위와 하위 값, 평균보다 높거나 낮은 값). 값은 바꾸지 마세요.",
    ],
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
        // Eight languages, five kinds, five actions, less the dimmed ones (a PDF
        // is not rewritten, proofread or continued).
        assert_eq!(checked, 8 * (5 * 5 - 3));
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
            // A workbook's five: summarize the data, explain a formula,
            // chart the selection, tidy the formats, find the outliers.
            (Kind::Spreadsheet, Quick::Rewrite, "read_sheet"),
            (Kind::Spreadsheet, Quick::Proofread, "read_sheet"),
            (Kind::Spreadsheet, Quick::Summarize, "edit_chart"),
            (Kind::Spreadsheet, Quick::Continue, "format_cells"),
            (Kind::Spreadsheet, Quick::Continue, "edit_sheet"),
            (Kind::Spreadsheet, Quick::Translate, "conditional_format"),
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

    /// The five buttons of a workbook are its own: the labels are only
    /// there for it, and each request tells the model what to do and with
    /// which tool, without writing anything it was not asked to.
    #[test]
    fn a_workbook_has_five_requests_of_its_own() {
        for language in Language::ALL {
            let names = labels(language, Kind::Spreadsheet).unwrap();
            assert_eq!(names.len(), 5);
            for kind in [Kind::Markdown, Kind::Word, Kind::Presentation, Kind::Pdf] {
                assert_eq!(labels(language, kind), None);
            }
            let ask = |action| prompt(language, Kind::Spreadsheet, action).unwrap();
            assert!(ask(Quick::Rewrite).contains("read_sheet"));
            assert!(ask(Quick::Proofread).contains("read_sheet"));
            assert!(ask(Quick::Summarize).contains("edit_chart"));
            for tool in ["format_cells", "edit_sheet"] {
                assert!(ask(Quick::Continue).contains(tool), "{language:?}");
            }
            assert!(ask(Quick::Translate).contains("conditional_format"));
            // The two that only read do not offer to write.
            for action in [Quick::Rewrite, Quick::Proofread] {
                for tool in [
                    "write_cells",
                    "format_cells",
                    "edit_sheet",
                    "edit_chart",
                    "conditional_format",
                ] {
                    assert!(
                        !ask(action).contains(tool),
                        "{language:?} {action:?} {tool}"
                    );
                }
            }
        }
        // The Chinese names are the ones of the brief.
        assert_eq!(
            labels(Language::ZhHans, Kind::Spreadsheet).unwrap()[3],
            "整理格式"
        );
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
        assert_eq!(on(Kind::Spreadsheet), [true; 5]);
        assert_eq!(on(Kind::Pdf), [false, false, true, false, true]);
        assert_eq!(availability(Kind::Pdf, Quick::Rewrite), Err(Why::Pdf));
        assert_eq!(mask(Kind::Markdown), 0b11111);
        assert_eq!(mask(Kind::Spreadsheet), 0b11111);
        assert_eq!(mask(Kind::Pdf), 0b10100);
        assert_eq!(Quick::from_index(4), Some(Quick::Translate));
        assert_eq!(Quick::from_index(5), None);
        assert_eq!(Quick::from_index(-1), None);
        for language in Language::ALL {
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
                w.slides_edit,
                w.slides_insert,
                w.slides_read,
                w.pdf_read,
                w.pdf_translate,
                w.note_pdf,
            ] {
                assert!(text.trim().len() > 8, "{language:?}");
                assert!(!text.starts_with(' ') && !text.ends_with(' '));
            }
            for text in w.sheet_requests {
                assert!(text.trim().len() > 20, "{language:?}");
                assert!(!text.starts_with(' ') && !text.ends_with(' '));
            }
            // Each button of a workbook has a short name of its own.
            let mut seen = std::collections::BTreeSet::new();
            for label in w.sheet_labels {
                assert!(seen.insert(label), "{language:?}: {label}");
                assert!(
                    !label.is_empty() && label.chars().count() <= 16,
                    "{language:?}: {label}"
                );
            }
        }
    }
}
