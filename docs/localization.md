# Localization

The interface is shown in English or Turkish (Settings → General → Language). The layer is `crates/ui/src/strings.rs`.

## How a text is translated

A language is one data file, `crates/ui/locales/<tag>.json`, mapping a key to a text. The code names the key. A key is the place
that shows the text followed by its first words (`findBarNoResults`), or `common…` when several places show it. A text a language
does not have is shown in English (`en.json`).

```json
{ "findBarNoResults": "No results" }
```

| Call | For |
| --- | --- |
| `tr("commonClose")` | a fixed text |
| `trf("key", &[&name])` | a text with values; a translation may reorder named places or leave one out |
| `trn(count, "oneKey", "manyKey")` | a count; both forms are keys |
| `uppercase(text)` | capitals by the rules of the language |

Text that is data (command titles, menu labels, assistant modes, automation templates, experiments and the fixed words of extension
panels) stays an English sentence and is passed to `tr` where it is shown, which finds the key by that sentence. So every text in
`en.json` has exactly one key. The stored name or id stays English, so never translate a value the code compares, saves or sends.

Extensions depend only on `ws-extensions`, whose contract carries no language. The interface translates their fixed words by
matching the English sentence; a sentence an extension builds from values stays English.

## Adding a language

1. Add `crates/ui/locales/<tag>.json` with the keys of `en.json`.
2. Add a variant to `Locale` in `strings.rs`, with its tag, its name and its catalog.

No screen code changes. `crates/ui/tests/strings.rs` then requires every key the screens ask for to be in the file, and rejects keys
`en.json` does not have.

## What stays English

- Prompts sent to assistants and the text of conversations.
- The activity log and messages written for diagnosis.
- Error messages produced by Git, hosting services, other programs and the crates under the interface.
- Marks that are read back from a message, such as `[Image #1]`.
- Language names and other proper names.

A change of language redraws the windows and menus at once. A text kept from the moment a view was made, such as the hint of a text
field, changes after a restart.
