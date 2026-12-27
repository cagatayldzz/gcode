// The helper of measure-inactive.sh: reads what macOS has counted for processes, and puts a window of its own in front of the
// app that is measured. Compiled by that script; nothing else runs it.
//
//   usage PID...   one row per process: CPU time, CPU time of the children it has collected, wakeups and energy, all since the
//                  process started, so that the difference of two readings is what happened between them
//   cover          an opaque window over the whole screen, which leaves every other window occluded
//   idle           seconds since the last key press, click or pointer move of anyone at the computer
//   focus          a small window that only takes the keyboard, which leaves other windows visible but unfocused

import AppKit
import Darwin

// The counters are in the processor's time units; this turns them into milliseconds.
func milliseconds(_ ticks: UInt64) -> Double {
  var base = mach_timebase_info_data_t()
  mach_timebase_info(&base)
  return Double(ticks) * Double(base.numer) / Double(base.denom) / 1_000_000
}

// One process's counters. A process that ended is left out, which the script sees as a missing row.
func usage(of pid: pid_t) {
  var info = rusage_info_v6()
  let read = withUnsafeMutablePointer(to: &info) { pointer in
    pointer.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(pid, RUSAGE_INFO_V6, $0) }
  }
  guard read == 0 else { return }
  let own = milliseconds(info.ri_user_time + info.ri_system_time)
  let children = milliseconds(info.ri_child_user_time + info.ri_child_system_time)
  // The energy is in nanojoules; Intel Macs report zero.
  print(
    "\(pid),\(own),\(children),\(info.ri_pkg_idle_wkups),\(info.ri_interrupt_wkups),\(Double(info.ri_energy_nj) / 1_000_000),\(info.ri_phys_footprint / 1024)")
}

// A window in front of everything else, until the script ends this process.
func show(covering: Bool) {
  let app = NSApplication.shared
  app.setActivationPolicy(.regular)
  let screen = NSScreen.main!.frame
  let frame = covering ? screen : NSRect(x: screen.maxX - 240, y: screen.minY + 40, width: 200, height: 80)
  let window = NSWindow(contentRect: frame, styleMask: covering ? [.borderless] : [.titled], backing: .buffered, defer: false)
  window.isOpaque = true
  window.backgroundColor = .darkGray
  window.title = "Measuring"
  // Above ordinary windows, so that nothing of the app shows through or comes back on top.
  if covering { window.level = .floating }
  window.makeKeyAndOrderFront(nil)
  app.activate(ignoringOtherApps: true)
  app.run()
}

let arguments = Array(CommandLine.arguments.dropFirst())
switch arguments.first {
case "usage": arguments.dropFirst().compactMap { pid_t($0) }.forEach(usage)
case "cover": show(covering: true)
case "focus": show(covering: false)
case "idle":
  // The value with every bit set asks about all kinds of input.
  print(Int(CGEventSource.secondsSinceLastEventType(.combinedSessionState, eventType: CGEventType(rawValue: ~0)!)))
default:
  FileHandle.standardError.write("Usage: inactive-probe usage PID... | idle | cover | focus\n".data(using: .utf8)!)
  exit(2)
}
