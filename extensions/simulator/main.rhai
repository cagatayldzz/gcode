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
  let content = if state.error != "" {
    #{ kind: "empty", icon: "icons/info.svg", title: "iOS Simulator unavailable", description: state.error }
  } else if !state.loaded {
    #{ kind: "spinner", text: "Loading devices…" }
  } else if rows.len() == 0 {
    #{ kind: "empty", icon: "icons/smartphone.svg", title: "No iOS devices", description: "Install an iOS simulator runtime and create a device in Xcode." }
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
  let android_content = if state.android_error != "" {
    #{ kind: "empty", icon: "icons/info.svg", title: "Android Emulator unavailable", description: state.android_error }
  } else if !state.loaded {
    #{ kind: "spinner", text: "Loading devices…" }
  } else if android_rows.len() == 0 {
    #{ kind: "empty", icon: "icons/smartphone.svg", title: "No Android devices", description: "Run Android setup to install the required tools and create a device." }
  } else {
    #{ kind: "list", children: android_rows }
  };
  #{ sidebar: #{ kind: "column", gap: "none", children: [
    #{ kind: "row", between: true, pad: true, children: [
      #{ kind: "text", text: "Simulator", style: "bold" },
      #{ kind: "button", id: "refresh", icon: "icons/refresh-cw.svg", tooltip: "Refresh devices", style: "ghost" }
    ] },
    #{ kind: "text", text: "iOS devices", style: "bold" },
    #{ kind: "text", text: "Select a device to open it in Apple Simulator.", tone: "muted", style: "small" },
    #{ kind: "scroll", id: "devices", children: [#{ kind: "column", gap: "small", children: [
      content,
      #{ kind: "text", text: "Android devices", style: "bold" },
      #{ kind: "text", text: "Select a virtual device to open Android Emulator.", tone: "muted", style: "small" },
      #{ kind: "button", id: "android-setup", label: "Set up Android Emulator", style: "outline", tooltip: "Install the Android SDK tools and a virtual device without Android Studio" },
      android_content
    ] }] }
  ] }, page: () }
}
