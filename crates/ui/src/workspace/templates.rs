//! Saving the open project as a template and starting a project from one. Copying runs off the interface thread and nothing in a
//! template is executed.

use super::*;
use crate::strings::{tr, trf};
use ws_storage::Templates;

impl Workspace {
  /// Name the open project's folder as a template.
  pub(super) fn save_template(&mut self, _: &crate::SaveProjectTemplate, window: &mut Window, cx: &mut Context<Self>) {
    let Some(root) = self.projects.active.clone().filter(|root| root.is_dir()) else {
      window.push_notification(crate::failure(tr("templatesOpenAProjectToSaveIt")), cx);
      return;
    };
    let name = root.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    self.ask_name(
      tr("templatesSaveAsTemplate"),
      tr("templatesTemplateName"),
      tr("templatesTheFolderIsCopiedWhenThe"),
      &name,
      window,
      cx,
      move |_, name, window, cx| {
        let name = name.trim();
        if name.is_empty() {
          return Err(tr("templatesNameTheTemplate").into());
        }
        let path = Templates::default_path();
        let mut templates = Templates::load(&path);
        templates.add(name, &root);
        templates.save(&path).map_err(|error| trf("templatesCouldNotSaveTheTemplateError", &[&error]))?;
        window.push_notification(Notification::success(trf("templatesSavedTheTemplateName", &[&name])), cx);
        Ok(())
      },
    );
  }

  /// List the templates; choosing one asks for the new folder.
  pub(super) fn new_from_template(&mut self, _: &crate::NewProjectFromTemplate, window: &mut Window, cx: &mut Context<Self>) {
    let templates = Templates::load(&Templates::default_path());
    let workspace = cx.entity().downgrade();
    window.open_dialog(cx, move |dialog, _, cx| {
      let muted = cx.theme().muted_foreground;
      let rows = templates.items.iter().map(|template| {
        let (workspace, folder) = (workspace.clone(), template.folder.clone());
        let name = template.name.clone();
        h_flex()
          .gap_2()
          .py_1()
          .child(
            v_flex()
              .flex_1()
              .min_w_0()
              .child(Label::new(template.name.clone()))
              .child(Label::new(crate::components::display_path(&template.folder)).text_size(crate::theme::FONT_SIZE_SM).text_color(muted)),
          )
          .child(Button::new(SharedString::from(format!("use-template-{}", template.name))).small().label(tr("templatesUse")).on_click(
            move |_, window, cx| {
              window.close_dialog(cx);
              let folder = folder.clone();
              let _ = workspace.update(cx, |this, cx| this.create_project_from(folder, window, cx));
            },
          ))
          .child(Button::new(SharedString::from(format!("forget-template-{name}"))).ghost().small().label(tr("commonForget")).on_click(
            move |_, window, cx| {
              let path = Templates::default_path();
              let mut templates = Templates::load(&path);
              templates.remove(&name);
              if let Err(error) = templates.save(&path) {
                window.push_notification(crate::failure(trf("templatesCouldNotSaveTheTemplatesError", &[&error])), cx);
              }
              window.close_dialog(cx);
            },
          ))
      });
      dialog.text_size(crate::theme::FONT_SIZE).centered_modal().title(tr("templatesNewProjectFromTemplate")).p_5().child(
        v_flex()
          .id("templates")
          .max_h_96()
          .overflow_y_scroll()
          .children(rows)
          .when(templates.items.is_empty(), |list| list.child(Label::new(tr("templatesNoTemplatesYetOpenAProject")).text_color(muted))),
      )
    });
  }

  /// Ask where the new project goes, copy the template there and open it.
  fn create_project_from(&mut self, template: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
    let start = template.parent().map(Path::to_path_buf).unwrap_or_default();
    let selected = cx.prompt_for_new_path(&start, Some("new-project"));
    cx.spawn_in(window, async move |this, cx| {
      let Ok(Ok(Some(destination))) = selected.await else { return };
      let target = destination.clone();
      let copied = cx.background_spawn(async move { ws_storage::create_from_template(&template, &target) }).await;
      let _ = this.update_in(cx, |this, window, cx| match copied {
        Ok(count) => {
          this.switch_project(window, cx, |projects| projects.add(destination));
          window.push_notification(Notification::success(trf("templatesCreatedTheProjectWithCountFile", &[&count])), cx);
        }
        Err(error) => window.push_notification(crate::failure(error), cx),
      });
    })
    .detach();
  }
}
