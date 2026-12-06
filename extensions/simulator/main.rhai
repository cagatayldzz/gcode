// Keep the device list and diagnostics in the extension's serializable state.
fn init() { #{ devices: [], error: "", loaded: false, selected: "" } }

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
  state
}

// Refresh devices on entry and boot a device only after the user selects it.
fn update(state, event) {
  if event.kind == "init" || (event.kind == "click" && event.id == "refresh") { return load(state); }
  if event.kind == "select" {
    let id = event.id;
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
    #{ kind: "empty", icon: "icons/info.svg", title: "Simulator unavailable", description: state.error }
  } else if !state.loaded {
    #{ kind: "spinner", text: "Loading devices…" }
  } else if rows.len() == 0 {
    #{ kind: "empty", icon: "icons/smartphone.svg", title: "No iOS devices", description: "Install an iOS simulator runtime and create a device in Xcode." }
  } else {
    #{ kind: "list", children: rows }
  };
  #{ sidebar: #{ kind: "column", gap: "none", children: [
    #{ kind: "row", between: true, pad: true, children: [
      #{ kind: "text", text: "Simulator", style: "bold" },
      #{ kind: "button", id: "refresh", icon: "icons/refresh-cw.svg", tooltip: "Refresh devices", style: "ghost" }
    ] },
    #{ kind: "text", text: "iOS devices", style: "bold" },
    #{ kind: "text", text: "Select a device to open it in Apple Simulator.", tone: "muted", style: "small" },
    #{ kind: "scroll", id: "devices", children: [content] }
  ] }, page: () }
}
