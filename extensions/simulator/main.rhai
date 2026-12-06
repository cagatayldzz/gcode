// Keep the device list and diagnostics in the extension's serializable state.
fn init() { #{ devices: [], android: [], error: "", android_error: "", loaded: false, selected: "" } }

// Ask the host for available iOS devices and keep failures visible in the sidebar.
fn load(state) {
  state.loaded = true;
  try {
    state.devices = simulator_devices();
    state.error = "";
  } catch (err) {
    state.devices = [];
    state.error = err.to_string();
  }
  // A missing SDK must not hide devices available on the other platform.
  try {
    state.android = android_devices();
    state.android_error = "";
  } catch (err) {
    state.android = [];
    state.android_error = err.to_string();
  }
  state
}

// Refresh devices on entry and boot a device only after the user selects it.
fn update(state, event) {
  if event.kind == "init" || (event.kind == "click" && event.id == "refresh") { return load(state); }
  if event.kind == "click" && event.id == "android-setup" {
    try {
      setup_android_emulator();
      notify("Android setup opened in Terminal. Review the prompts, then refresh the device list.");
    } catch (err) {
      state.android_error = err.to_string();
    }
    return state;
  }
  if event.kind == "select" {
    let id = event.id;
    if id.starts_with("android:") {
      let name = id.sub_string(8);
      for device in state.android {
        if device.id == name {
          try {
            open_android_emulator(name);
            state.selected = id;
            state.android_error = "";
          } catch (err) {
            state.android_error = err.to_string();
          }
          return state;
        }
      }
      return state;
    }
    for device in state.devices {
      if device.id == id {
        try {
          open_simulator(id);
          state.selected = id;
          return load(state);
        } catch (err) {
          state.error = err.to_string();
        }
      }
    }
  }
  state
}

// Pair the platform heading with its device count after discovery succeeds.
fn section(title, count, ready, content) {
  let heading = [#{ kind: "text", text: title, style: "bold" }];
  if ready {
    heading.push(#{ kind: "badge", text: count.to_string(), tone: "muted" });
  }
  #{ kind: "column", gap: "small", children: [
    #{ kind: "row", between: true, children: heading },
    content
  ] }
}

// Render an inline status with an optional setup action instead of a large empty-state illustration.
fn status(title, description, setup) {
  let children = [
    #{ kind: "text", text: title, style: "bold" },
    #{ kind: "text", text: description, style: "small", tone: "muted" }
  ];
  if setup {
    children.push(#{ kind: "row", children: [
      #{ kind: "button", id: "android-setup", label: "Set up Android Emulator", style: "primary", tooltip: "Install Android SDK tools without Android Studio" }
    ] });
  }
  #{ kind: "column", gap: "small", children: children }
}

// Present device identity and boot state using standard extension list elements.
fn view(state) {
  let rows = [];
  for device in state.devices {
    let runtime = device.runtime;
    runtime.replace("com.apple.CoreSimulator.SimRuntime.iOS-", "iOS ");
    runtime.replace("-", ".");
    rows.push(#{ kind: "item", id: device.id, title: device.name, subtitle: `${runtime} · ${device.state}`,
      icon: "icons/smartphone.svg", selected: state.selected == device.id });
  }
  let content = if state.error != "" && rows.len() > 0 {
    #{ kind: "column", gap: "small", children: [
      status("Could not open iOS Simulator", state.error, false),
      #{ kind: "list", children: rows }
    ] }
  } else if state.error != "" {
    status("iOS Simulator unavailable", state.error, false)
  } else if !state.loaded {
    #{ kind: "spinner", text: "Loading devices…" }
  } else if rows.len() == 0 {
    status("No iOS devices", "Install an iOS simulator runtime and create a device in Xcode.", false)
  } else {
    #{ kind: "list", children: rows }
  };
  // Android's identifiers are names, so prefix their row IDs to avoid collisions with iOS device IDs.
  let android_rows = [];
  for device in state.android {
    let id = `android:${device.id}`;
    android_rows.push(#{ kind: "item", id: id, title: device.name, subtitle: "Android virtual device",
      icon: "icons/smartphone.svg", selected: state.selected == id });
  }
  let android_content = if state.android_error != "" && android_rows.len() > 0 {
    #{ kind: "column", gap: "small", children: [
      status("Could not open Android Emulator", state.android_error, false),
      #{ kind: "list", children: android_rows }
    ] }
  } else if state.android_error != "" {
    status("Android Emulator unavailable", state.android_error, true)
  } else if !state.loaded {
    #{ kind: "spinner", text: "Loading devices…" }
  } else if android_rows.len() == 0 {
    status("No Android devices", "Run setup to install the required tools and create a device.", true)
  } else {
    #{ kind: "list", children: android_rows }
  };
  #{ sidebar: #{ kind: "column", gap: "none", children: [
    #{ kind: "column", pad: true, children: [#{ kind: "row", between: true, children: [
      #{ kind: "text", text: "Simulator", style: "bold" },
      #{ kind: "button", id: "refresh", icon: "icons/refresh-cw.svg", tooltip: "Refresh devices", style: "ghost" }
    ] }] },
    #{ kind: "divider" },
    #{ kind: "scroll", id: "devices", children: [#{ kind: "column", gap: "medium", pad: true, children: [
      section("iOS devices", rows.len(), state.loaded && (state.error == "" || rows.len() > 0), content),
      #{ kind: "divider" },
      section("Android devices", android_rows.len(), state.loaded && (state.android_error == "" || android_rows.len() > 0), android_content)
    ] }] }
  ] }, page: () }
}
