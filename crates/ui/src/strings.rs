//! The interface's own texts in the languages it has. A text is found by key; a language or a key without a translation shows the
//! English one, so a partial translation never shows an empty label.

/// The languages the interface can be shown in.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Locale {
  #[default]
  English,
  Turkish,
}

impl Locale {
  /// Reads a language tag such as `tr` or `tr-TR`; anything unknown is English.
  pub fn from_tag(tag: &str) -> Self {
    match tag.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase().as_str() {
      "tr" => Self::Turkish,
      _ => Self::English,
    }
  }

  /// The tag stored in the preferences.
  pub fn tag(self) -> &'static str {
    match self {
      Self::English => "en",
      Self::Turkish => "tr",
    }
  }

  /// The language's name in itself, for a picker.
  pub fn name(self) -> &'static str {
    match self {
      Self::English => "English",
      Self::Turkish => "Türkçe",
    }
  }

  /// Every language, in the order a picker lists them.
  pub const ALL: [Locale; 2] = [Locale::English, Locale::Turkish];
}

/// The English texts: the reference every other language is checked against.
const ENGLISH: &[(&str, &str)] = &[
  ("welcome.title", "Welcome"),
  ("welcome.headline", "Hi. Let's set up your workspace."),
  ("welcome.tagline", "{name} keeps your projects, terminals and coding agents in one window."),
  ("welcome.start", "Get started"),
  ("welcome.intro", "A few optional steps to get going. You can come back to them from the command palette."),
  ("welcome.add_project", "Add a project"),
  ("welcome.connect", "Connect an account"),
  ("welcome.shortcuts", "See the keyboard shortcuts"),
  ("welcome.restore", "Restore from a backup"),
  ("welcome.skip", "Not now"),
];

/// The Turkish texts. A key missing here shows the English text.
const TURKISH: &[(&str, &str)] = &[
  ("welcome.title", "Hoş geldiniz"),
  ("welcome.headline", "Merhaba. Çalışma alanını hazırlayalım."),
  ("welcome.tagline", "{name} projelerini, terminallerini ve kodlama ajanlarını tek pencerede toplar."),
  ("welcome.start", "Başla"),
  ("welcome.intro", "Başlamak için isteğe bağlı birkaç adım. Komut paletinden istediğiniz zaman geri dönebilirsiniz."),
  ("welcome.add_project", "Proje ekle"),
  ("welcome.connect", "Hesap bağla"),
  ("welcome.shortcuts", "Klavye kısayollarına bak"),
  ("welcome.restore", "Yedekten geri yükle"),
  ("welcome.skip", "Şimdi değil"),
];

/// Turkish titles of the command palette's commands, by their English title. A command without one keeps its English title, and the
/// English title always stays searchable.
const TURKISH_COMMANDS: &[(&str, &str)] = &[
  ("Go to File", "Dosyaya Git"),
  ("Search in Project", "Projede Ara"),
  ("Add Project", "Proje Ekle"),
  ("Settings", "Ayarlar"),
  ("Check for Updates", "Güncellemeleri Denetle"),
  ("Show Welcome", "Karşılamayı Göster"),
  ("Show Notifications", "Bildirimleri Göster"),
  ("Keyboard Shortcuts", "Klavye Kısayolları"),
  ("Keyboard Shortcuts: Edit", "Klavye Kısayolları: Düzenle"),
  ("Go to Line", "Satıra Git"),
  ("Go to Symbol in Project", "Projede Sembole Git"),
  ("Go to Package", "Pakete Git"),
  ("Insert Snippet", "Kod Parçacığı Ekle"),
  ("Find in File", "Dosyada Bul"),
  ("Replace in File", "Dosyada Değiştir"),
  ("Find All References", "Tüm Referansları Bul"),
  ("Rename Symbol", "Sembolü Yeniden Adlandır"),
  ("Outline", "Anahatlar"),
  ("Next Problem", "Sonraki Sorun"),
  ("Previous Problem", "Önceki Sorun"),
  ("Format Document", "Belgeyi Biçimlendir"),
  ("Format Selection", "Seçimi Biçimlendir"),
  ("Quick Fix", "Hızlı Düzeltme"),
  ("Toggle Line Comment", "Satır Yorumunu Aç/Kapat"),
  ("Toggle Block Comment", "Blok Yorumunu Aç/Kapat"),
  ("Move Line Up", "Satırı Yukarı Taşı"),
  ("Move Line Down", "Satırı Aşağı Taşı"),
  ("Copy Line Up", "Satırı Yukarı Kopyala"),
  ("Copy Line Down", "Satırı Aşağı Kopyala"),
  ("Delete Line", "Satırı Sil"),
  ("Add Next Occurrence", "Sonraki Eşleşmeyi Ekle"),
  ("Close Tab", "Sekmeyi Kapat"),
  ("New Terminal", "Yeni Terminal"),
  ("Toggle Terminal", "Terminali Aç/Kapat"),
  ("Toggle Terminal Dock", "Terminal Panelini Aç/Kapat"),
  ("Split Terminal Right", "Terminali Sağa Böl"),
  ("Split Terminal Down", "Terminali Aşağı Böl"),
  ("Terminal: Show Running Commands", "Terminal: Çalışan Komutları Göster"),
  ("Terminal: Stop Running Command", "Terminal: Çalışan Komutu Durdur"),
  ("Terminal: New SSH Session", "Terminal: Yeni SSH Oturumu"),
  ("Show Project Scripts", "Proje Betiklerini Göster"),
  ("Trust This Project", "Bu Projeye Güven"),
  ("Revoke Trust for This Project", "Bu Projenin Güvenini Kaldır"),
  ("Workspace: Export Projects", "Çalışma Alanı: Projeleri Dışa Aktar"),
  ("Workspace: Import Projects", "Çalışma Alanı: Projeleri İçe Aktar"),
  ("Environment: Set Variable", "Ortam: Değişken Ayarla"),
  ("Environment: Switch Profile", "Ortam: Profil Değiştir"),
  ("Git: Search Commit Messages", "Git: Commit Mesajlarında Ara"),
  ("Git: Search Commit Changes", "Git: Commit Değişikliklerinde Ara"),
  ("Git: Submodules", "Git: Alt Modüller"),
  ("Git: Show Reflog", "Git: Reflog'u Göster"),
  ("Git: Commit Signing and Hooks", "Git: Commit İmzalama ve Hook'lar"),
  ("GitHub: Show Workflow Runs", "GitHub: Workflow Çalışmalarını Göster"),
  ("GitHub: Review Pull Request", "GitHub: Pull Request'i İncele"),
  ("Show Branch Stashes", "Dal Stash'lerini Göster"),
  ("View Repository on Host", "Depoyu Sunucuda Görüntüle"),
];

/// The title of a palette command in `locale`; the English one when there is no translation.
pub fn command_title(locale: Locale, english: &'static str) -> &'static str {
  match locale {
    Locale::English => english,
    Locale::Turkish => TURKISH_COMMANDS.iter().find(|(name, _)| *name == english).map_or(english, |(_, turkish)| turkish),
  }
}

/// The English titles that have a Turkish one, so a test can check each still names a command.
pub fn translated_command_titles() -> impl Iterator<Item = &'static str> {
  TURKISH_COMMANDS.iter().map(|(english, _)| *english)
}

/// The keys every language is expected to have.
pub fn keys() -> impl Iterator<Item = &'static str> {
  ENGLISH.iter().map(|(key, _)| *key)
}

/// The text for `key` in `locale`, or in English when that language has none, or the key itself when even English has none.
pub fn text(locale: Locale, key: &'static str) -> &'static str {
  let table = match locale {
    Locale::English => ENGLISH,
    Locale::Turkish => TURKISH,
  };
  let find = |table: &'static [(&'static str, &'static str)]| table.iter().find(|(name, _)| *name == key).map(|(_, text)| *text);
  find(table).or_else(|| find(ENGLISH)).unwrap_or(key)
}

/// Whether `locale` has a translation for every key. English always does.
pub fn missing(locale: Locale) -> Vec<&'static str> {
  let table = match locale {
    Locale::English => ENGLISH,
    Locale::Turkish => TURKISH,
  };
  keys().filter(|key| !table.iter().any(|(name, _)| name == key)).collect()
}
