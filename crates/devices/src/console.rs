//! A connection to the console of a running emulator, kept open: a command takes a moment, where starting `adb` for each takes many
//! times that.

use std::{
  io::{BufRead as _, BufReader, Write as _},
  net::{Ipv4Addr, TcpStream},
  time::Duration,
};

/// How long the console may take to answer.
const SHORT: Duration = Duration::from_secs(5);

/// An open and admitted console.
#[derive(Debug)]
pub struct Console {
  port: u16,
  lines: BufReader<TcpStream>,
}

impl Console {
  /// Connects to the console listening on `port` of this computer and gives it `token`, the word the emulator keeps in
  /// `~/.emulator_console_auth_token` to tell its own user from others.
  pub fn connect(port: u16, token: &str) -> Result<Console, String> {
    let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).map_err(|error| error.to_string())?;
    stream.set_read_timeout(Some(SHORT)).and_then(|()| stream.set_write_timeout(Some(SHORT))).map_err(|error| error.to_string())?;
    let mut console = Console { port, lines: BufReader::new(stream) };
    // The greeting ends like an answer does.
    console.answer()?;
    if !token.is_empty() {
      console.run(&format!("auth {token}"))?;
    }
    Ok(console)
  }

  /// The port it is connected to.
  pub fn port(&self) -> u16 {
    self.port
  }

  /// Sends one command and waits for it to be done.
  pub fn run(&mut self, command: &str) -> Result<(), String> {
    writeln!(self.lines.get_mut(), "{command}").map_err(|error| error.to_string())?;
    self.answer()
  }

  /// Reads lines up to the one that closes an answer: `OK`, or `KO` with the reason.
  fn answer(&mut self) -> Result<(), String> {
    let mut line = String::new();
    loop {
      line.clear();
      if self.lines.read_line(&mut line).map_err(|error| error.to_string())? == 0 {
        return Err("The emulator closed its console.".into());
      }
      let said = line.trim_end();
      if said == "OK" {
        return Ok(());
      }
      if let Some(reason) = said.strip_prefix("KO") {
        return Err(reason.trim_start_matches(':').trim().to_owned());
      }
    }
  }
}
