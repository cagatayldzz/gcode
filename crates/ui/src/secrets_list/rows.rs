//! The parts the secrets list draws: the form, the rows, the groups and the import and export panels.

use super::{access_item, ExportFormat, ImportDraft, SecretsList};
use crate::components::KeyboardStop as _;
use crate::menu::MenuButton as _;
use crate::strings::{tr, trf};
use crate::{
  components::{icon_tile, soft_input},
  theme::{colors, FONT_SIZE_SM},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
  component::{
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    label::Label,
    menu::PopupMenuItem,
    v_flex, ActiveTheme as _, Disableable as _, Icon, Sizable as _,
  },
  *,
};
use ws_hosting::{secrets_transfer::Content, SecretKind};
use ws_storage::ProcessKind;

impl SecretsList {
  /// The form that adds a secret: name, category with a menu of the existing ones, value or file.
  pub(super) fn form(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let theme = cx.theme().clone();
    let chosen = self.file.as_ref().and_then(|path| path.file_name()).map(|name| name.to_string_lossy().into_owned());
    let (categories, list) = (self.secrets.categories(), cx.entity());
    v_flex()
      .gap_2()
      .p_3()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .child(
        h_flex().gap_2().items_center().child(div().flex_1().child(soft_input(&self.name, cx))).child(
          div().flex_1().child(
            soft_input(&self.category, cx).suffix(
              Button::new("secret-category-pick")
                .ghost()
                .xsmall()
                .icon(Icon::empty().path("icons/chevron-down.svg"))
                .tooltip(tr("rowsPickAnExistingCategory"))
                .native_dropdown_menu(move |menu, _, _| {
                  let mut menu = menu;
                  for category in &categories {
                    let (list, category) = (list.clone(), category.clone());
                    menu = menu.item(PopupMenuItem::new(category.clone()).on_click(move |_, window, cx| {
                      list.update(cx, |this, cx| this.category.update(cx, |input, cx| input.set_value(category.clone(), window, cx)))
                    }));
                  }
                  menu
                }),
            ),
          ),
        ),
      )
      .child(soft_input(&self.description, cx))
      .child(
        h_flex()
          .gap_2()
          .items_center()
          .child(
            div()
              .flex_1()
              .when(chosen.is_none(), |cell| cell.child(soft_input(&self.value, cx).mask_toggle()))
              .when_some(chosen.clone(), |cell, name| cell.child(Label::new(trf("rowsFileName", &[&name])).text_color(theme.muted_foreground))),
          )
          .child(
            Button::new("secret-file")
              .label(if chosen.is_some() { tr("rowsChangeFile") } else { tr("rowsUseAFile") })
              .icon(Icon::empty().path("icons/file.svg"))
              .small()
              .outline()
              .on_click(cx.listener(|this, _, _, cx| this.choose_file(cx))),
          )
          .child(
            Button::new("secret-add")
              .label(tr("commonSave"))
              .icon(Icon::empty().path("icons/plus.svg"))
              .small()
              .outline()
              .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
          ),
      )
      .children(self.error.clone().map(|error| Label::new(error).text_size(FONT_SIZE_SM).text_color(theme.danger)))
  }

  /// One row: a checkbox, the icon, the name (or its rename field) and what it holds, who receives it and a menu of actions.
  pub(super) fn row(&self, item: &ws_hosting::Secret, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let (icon, detail) = match &item.kind {
      SecretKind::Text => ("icons/key-round.svg", tr("commonValue").to_string()),
      SecretKind::File { file_name } => ("icons/file.svg", trf("rowsFileFileName", &[&file_name])),
    };
    let (moved, started, ticked) = (item.name.clone(), item.name.clone(), item.name.clone());
    let (categories, current, list) = (self.secrets.categories(), item.category.clone(), cx.entity());
    let moving = self.moving.as_deref() == Some(item.name.as_str());
    let renaming = self.renaming.as_deref() == Some(item.name.as_str());
    let describing = self.describing.as_deref() == Some(item.name.as_str());
    let description = item.description.clone();
    let palette = colors(cx);
    let receivers = self.receivers(&item.name, cx);
    let selected = self.selected.contains(&item.name);
    let menu_list = list.clone();
    let name = item.name.clone();
    let model = self.model.clone();
    h_flex()
      .id(SharedString::from(format!("secret-{}", item.name)))
      .gap_3()
      .items_center()
      .px_3()
      .py_2()
      .hover(|row| row.bg(palette.hover))
      .child(
        Checkbox::new(SharedString::from(format!("secret-pick-{}", item.name)))
          .accessibility_label(trf("rowsSelect", &[&item.name]))
          .checked(selected)
          .on_click(cx.listener(move |this, checked: &bool, _, cx| this.toggle(&ticked, *checked, cx))),
      )
      .child(icon_tile(icon, None, &palette))
      .child(if renaming {
        // The row's own field for the new name, with a button that gives up.
        h_flex()
          .flex_1()
          .min_w_0()
          .gap_1()
          .items_center()
          .child(div().flex_1().child(soft_input(&self.rename_input, cx)))
          .child(
            Button::new(SharedString::from(format!("secret-rename-cancel-{}", item.name)))
              .ghost()
              .xsmall()
              .icon(Icon::empty().path("icons/x.svg"))
              .tooltip(tr("commonCancel"))
              .on_click(cx.listener(|this, _, _, cx| {
                this.renaming = None;
                cx.notify();
              })),
          )
          .into_any_element()
      } else {
        v_flex()
          .flex_1()
          .min_w_0()
          .child(Label::new(item.name.clone()).font_weight(FontWeight::MEDIUM))
          .child(Label::new(detail).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground))
          .when(!describing && !description.is_empty(), |column| column.child(Label::new(description.clone()).text_size(FONT_SIZE_SM)))
          .when(describing, |column| {
            // The row's own field for the description, with a button that gives up.
            column.child(
              h_flex().gap_1().items_center().child(div().flex_1().child(soft_input(&self.describe_input, cx))).child(
                Button::new(SharedString::from(format!("secret-describe-cancel-{}", item.name)))
                  .ghost()
                  .xsmall()
                  .icon(Icon::empty().path("icons/x.svg"))
                  .tooltip(tr("commonCancel"))
                  .on_click(cx.listener(|this, _, _, cx| {
                    this.describing = None;
                    cx.notify();
                  })),
              ),
            )
          })
          .into_any_element()
      })
      // Who receives it, without opening its menu.
      .children(receivers.into_iter().map(|receiver| {
        div().flex_none().px_1p5().rounded_md().bg(palette.surface_alt).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground).child(receiver)
      }))
      // The field for a category that does not exist yet, while one is being typed.
      .when(moving, |row| row.child(div().w_40().flex_none().child(soft_input(&self.move_input, cx))))
      .child(
        Button::new(SharedString::from(format!("secret-actions-{}", item.name)))
          .ghost()
          .xsmall()
          .icon(Icon::empty().path("icons/ellipsis.svg"))
          .tooltip(tr("commonActions"))
          .native_dropdown_menu(move |menu, _, cx| {
            let (rename, replace, delete) = (menu_list.clone(), menu_list.clone(), menu_list.clone());
            let (n1, n2, n3, n4, n5) = (name.clone(), name.clone(), name.clone(), name.clone(), name.clone());
            let (describe, n6) = (menu_list.clone(), name.clone());
            let mut menu = menu
              .item(
                PopupMenuItem::new(tr("commonRename"))
                  .on_click(move |_, window, cx| rename.update(cx, |this, cx| this.start_rename(n1.clone(), window, cx))),
              )
              .item(
                PopupMenuItem::new(tr("commonEditDescription"))
                  .on_click(move |_, window, cx| describe.update(cx, |this, cx| this.start_describing(n6.clone(), window, cx))),
              )
              .item(
                PopupMenuItem::new(tr("rowsReplaceValue"))
                  .on_click(move |_, window, cx| replace.update(cx, |this, cx| this.start_replace(&n2, window, cx))),
              )
              .item(PopupMenuItem::new(tr("rowsCopyName")).on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(n3.clone()));
              }))
              .separator()
              .label(tr("rowsMoveTo"));
            for category in categories.iter().filter(|category| **category != current) {
              let (list, name, target) = (menu_list.clone(), moved.clone(), category.clone());
              menu = menu
                .item(PopupMenuItem::new(category.clone()).on_click(move |_, _, cx| list.update(cx, |this, cx| this.move_to(&name, &target, cx))));
            }
            let (list_new, name_new) = (menu_list.clone(), started.clone());
            menu = menu.item(
              PopupMenuItem::new(tr("rowsNewCategory"))
                .on_click(move |_, window, cx| list_new.update(cx, |this, cx| this.start_moving(name_new.clone(), window, cx))),
            );
            if !current.is_empty() {
              let (list, name) = (menu_list.clone(), moved.clone());
              menu = menu
                .item(PopupMenuItem::new(tr("commonNoCategory")).on_click(move |_, _, cx| list.update(cx, |this, cx| this.move_to(&name, "", cx))));
            }
            let menu = menu
              .separator()
              .label(tr("rowsWhoMayReceiveIt"))
              .item(access_item(&menu_list, &model, &n5, None, Some(ProcessKind::Shell), tr("rowsShellsInEveryTrustedProject"), cx))
              .item(access_item(&menu_list, &model, &n5, None, Some(ProcessKind::Script), tr("rowsScriptsInEveryTrustedProject"), cx))
              .item(access_item(&menu_list, &model, &n5, None, Some(ProcessKind::Agent), tr("rowsAgentsInEveryTrustedProject"), cx));
            // A project grant is listed for each trusted project: an untrusted one gets nothing even if it is ticked.
            let menu = model.read(cx).trust.projects.clone().into_iter().fold(menu, |menu, project| {
              let folder = project.file_name().map_or_else(|| project.display().to_string(), |name| name.to_string_lossy().into_owned());
              menu.item(access_item(&menu_list, &model, &n5, Some(project), None, &trf("rowsEverythingInFolder", &[&folder]), cx))
            });
            menu.separator().item(
              PopupMenuItem::new(tr("commonDelete"))
                .on_click(move |_, window, cx| delete.update(cx, |this, cx| this.confirm_delete(vec![n4.clone()], window, cx))),
            )
          }),
      )
  }

  /// Short words for who may receive a secret: the kinds of process in every trusted project, and how many projects get it for
  /// everything. Empty when nobody does.
  pub(super) fn receivers(&self, name: &str, cx: &App) -> Vec<String> {
    let trust = &self.model.read(cx).trust;
    let grants = trust.grants.iter().filter(|grant| grant.secret == name);
    let kinds = grants.clone().filter(|grant| grant.project.is_none()).filter_map(|grant| grant.process).map(|process| match process {
      ProcessKind::Shell => tr("rowsShells"),
      ProcessKind::Script => tr("rowsScripts"),
      ProcessKind::Agent => tr("commonAgents"),
    });
    let mut words: Vec<String> = kinds.map(str::to_owned).collect();
    match grants.filter(|grant| grant.project.is_some()).count() {
      0 => {}
      1 => words.push(tr("rows1Project").to_owned()),
      count => words.push(trf("rowsCountProjects", &[&count])),
    }
    words
  }

  /// The title row of a category: a checkbox that ticks the whole group, a fold toggle, the name and how many secrets it holds.
  pub(super) fn group_header(&self, category: &str, names: Vec<String>, cx: &mut Context<Self>) -> impl IntoElement {
    let theme = cx.theme().clone();
    let folded = self.collapsed.contains(category);
    let title = if category.is_empty() { tr("commonNoCategory").to_string() } else { category.to_owned() };
    let key = category.to_owned();
    let count = names.len();
    let all = names.iter().all(|name| self.selected.contains(name));
    h_flex()
      .gap_3()
      .items_center()
      .px_3()
      .py_2p5()
      .child(
        Checkbox::new(SharedString::from(format!("secret-group-pick-{category}")))
          .accessibility_label(trf("rowsSelectAllInCategory", &[&category]))
          .checked(all)
          .on_click(cx.listener(move |this, checked: &bool, _, cx| {
            for name in &names {
              this.toggle(name, *checked, cx);
            }
          })),
      )
      .child(
        h_flex()
          .id(SharedString::from(format!("secret-group-{category}")))
          .keyboard_row(cx)
          .aria_label(title.clone())
          .gap_1()
          .items_center()
          .cursor_pointer()
          .on_click(cx.listener(move |this, _, _, cx| {
            if !this.collapsed.remove(&key) {
              this.collapsed.insert(key.clone());
            }
            cx.notify();
          }))
          .child(
            Icon::empty().path(if folded { "icons/chevron-right.svg" } else { "icons/chevron-down.svg" }).size_4().text_color(theme.muted_foreground),
          )
          .child(Label::new(title).font_weight(FontWeight::SEMIBOLD))
          .child(
            div()
              .px_1p5()
              .rounded_md()
              .bg(colors(cx).surface_alt)
              .text_size(FONT_SIZE_SM)
              .text_color(theme.muted_foreground)
              .child(count.to_string()),
          ),
      )
  }

  /// The two ways to export, as a dropdown menu of `names`.
  pub(super) fn export_menu(&self, id: &'static str, label: &'static str, names: Vec<String>, cx: &mut Context<Self>) -> impl IntoElement {
    let list = cx.entity();
    Button::new(id)
      .label(label)
      .icon(Icon::empty().path("icons/upload.svg"))
      .small()
      .outline()
      .disabled(self.working || names.is_empty())
      .native_dropdown_menu(move |menu, _, _| {
        let (env, bundle, sealed) = (list.clone(), list.clone(), list.clone());
        let (env_names, bundle_names, sealed_names) = (names.clone(), names.clone(), names.clone());
        menu
          .item(PopupMenuItem::new(tr("rowsAsEncryptedBundleValuesAndFiles")).on_click(move |_, window, cx| {
            sealed.update(cx, |this, cx| this.confirm_export(sealed_names.clone(), ExportFormat::Encrypted, window, cx))
          }))
          .item(
            PopupMenuItem::new(tr("rowsAsEnvFileValuesOnly"))
              .on_click(move |_, window, cx| env.update(cx, |this, cx| this.confirm_export(env_names.clone(), ExportFormat::Env, window, cx))),
          )
          .item(
            PopupMenuItem::new(tr("rowsAsPlainBundleValuesAndFiles")).on_click(move |_, window, cx| {
              bundle.update(cx, |this, cx| this.confirm_export(bundle_names.clone(), ExportFormat::Bundle, window, cx))
            }),
          )
      })
  }

  /// The review of a file chosen for import: what it holds, whether to replace the secrets that exist, and the confirm button.
  pub(super) fn import_review(&self, draft: &ImportDraft, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let theme = cx.theme().clone();
    let files = draft.items.iter().filter(|item| matches!(item.content, Content::File { .. })).count();
    let fresh = draft.items.len() - draft.conflicts;
    let mut summary = trf("rowsSecretSFreshNew", &[&draft.items.len(), &fresh]);
    if draft.conflicts > 0 {
      summary.push_str(&trf("rowsAlreadyStored", &[&draft.conflicts]));
    }
    if files > 0 {
      summary.push_str(&trf("rowsFilesFileS", &[&files]));
    }
    v_flex()
      .gap_2()
      .p_3()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .child(Label::new(trf("rowsImport", &[&draft.source])).font_weight(FontWeight::SEMIBOLD))
      .child(Label::new(summary).text_size(FONT_SIZE_SM).text_color(theme.muted_foreground))
      .when(draft.conflicts > 0, |panel| {
        panel.child(
          Checkbox::new("secret-import-replace")
            .label(trf("rowsReplaceTheThatAlreadyExistOtherwise", &[&draft.conflicts]))
            .checked(draft.replace)
            .on_click(cx.listener(|this, checked: &bool, _, cx| {
              if let Some(draft) = this.import.as_mut() {
                draft.replace = *checked;
              }
              cx.notify();
            })),
        )
      })
      .child(
        h_flex()
          .gap_2()
          .child(
            Button::new("secret-import-run")
              .label(tr("commonImport"))
              .icon(Icon::empty().path("icons/download.svg"))
              .small()
              .outline()
              .disabled(self.working)
              .on_click(cx.listener(|this, _, window, cx| this.run_import(window, cx))),
          )
          .child(Button::new("secret-import-cancel").label(tr("commonCancel")).small().ghost().on_click(cx.listener(|this, _, _, cx| {
            this.import = None;
            cx.notify();
          }))),
      )
  }

  /// The password panel of an encrypted export (two fields) or of an encrypted file being imported (one field).
  pub(super) fn password_panel(&self, title: SharedString, confirm: bool, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    v_flex()
      .gap_2()
      .p_3()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .child(Label::new(title).font_weight(FontWeight::SEMIBOLD))
      .child(soft_input(&self.password, cx).mask_toggle())
      .when(confirm, |panel| {
        panel
          .child(soft_input(&self.password_again, cx).mask_toggle())
          .child(Label::new(tr("rowsThePasswordCannotBeRecoveredWithout")).text_size(FONT_SIZE_SM).text_color(cx.theme().muted_foreground))
      })
      .child(
        h_flex()
          .gap_2()
          .child(
            Button::new("secret-password-run")
              .label(if confirm { tr("commonChooseWhere") } else { tr("rowsUnlock") })
              .small()
              .outline()
              .disabled(self.working)
              .on_click(cx.listener(move |this, _, window, cx| if confirm { this.seal_export(window, cx) } else { this.unlock(window, cx) })),
          )
          .child(Button::new("secret-password-cancel").label(tr("commonCancel")).small().ghost().on_click(cx.listener(|this, _, window, cx| {
            (this.sealing, this.locked, this.error) = (None, None, None);
            this.clear_passwords(window, cx);
            cx.notify();
          }))),
      )
  }

  /// The bar shown while secrets are ticked: how many, and the actions that apply to all of them.
  pub(super) fn selection_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
    let palette = colors(cx);
    let theme = cx.theme().clone();
    let mut names: Vec<String> = self.selected.iter().cloned().collect();
    names.sort();
    let (categories, list) = (self.secrets.categories(), cx.entity());
    let (move_names, delete_names) = (names.clone(), names.clone());
    let delete_list = list.clone();
    h_flex()
      .gap_2()
      .items_center()
      .px_3()
      .py_2()
      .rounded_md()
      .border_1()
      .border_color(palette.border)
      .child(div().flex_1().child(Label::new(trf("rowsSelected", &[&names.len()])).text_color(theme.muted_foreground)))
      .child(
        Button::new("secret-bulk-move")
          .label(tr("rowsMoveTo"))
          .icon(Icon::empty().path("icons/folder-input.svg"))
          .small()
          .outline()
          .native_dropdown_menu(move |menu, _, _| {
            let mut menu = menu;
            for category in &categories {
              let (list, names, target) = (list.clone(), move_names.clone(), category.clone());
              menu = menu
                .item(PopupMenuItem::new(category.clone()).on_click(move |_, _, cx| list.update(cx, |this, cx| this.move_many(&names, &target, cx))));
            }
            let (list, names) = (list.clone(), move_names.clone());
            menu.item(PopupMenuItem::new(tr("commonNoCategory")).on_click(move |_, _, cx| list.update(cx, |this, cx| this.move_many(&names, "", cx))))
          }),
      )
      .child(self.export_menu("secret-bulk-export", tr("rowsExport"), names, cx))
      .child(
        Button::new("secret-bulk-delete")
          .label(tr("commonDelete"))
          .icon(Icon::empty().path("icons/trash.svg"))
          .small()
          .outline()
          .disabled(self.working)
          .on_click(move |_, window, cx| {
            let names = delete_names.clone();
            delete_list.update(cx, |this, cx| this.confirm_delete(names, window, cx));
          }),
      )
      .child(Button::new("secret-bulk-clear").label(tr("commonClear")).small().ghost().on_click(cx.listener(|this, _, _, cx| {
        this.selected.clear();
        cx.notify();
      })))
  }
}
