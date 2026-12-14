//! `furikaerukoto`: thin command-line client that talks to the daemon over D-Bus.
//!
//! Exit status: 0 on success, 1 if the daemon failed or could not be reached,
//! 2 for a usage error.

#![forbid(unsafe_code)]
#![warn(clippy::pedantic)]

use std::process::ExitCode;

use furikaerukoto_cli::{Command, USAGE, client, format_status, parse};

fn main() -> ExitCode {
    let command = match parse(std::env::args().skip(1)) {
        Ok(command) => command,
        Err(e) => {
            eprint!("furikaerukoto: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if command == Command::Help {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }

    let result = zbus::block_on(async {
        let conn = zbus::Connection::session()
            .await
            .map_err(|e| format!("cannot connect to the session bus: {e}"))?;
        match command {
            Command::Save => client::save(&conn).await.map(|path| format!("{path}\n")),
            Command::Status => client::status(&conn).await.map(|s| format_status(&s)),
            Command::Start => client::start(&conn).await.map(|()| String::new()),
            Command::Stop => client::stop(&conn).await.map(|()| String::new()),
            Command::Help => unreachable!("handled above"),
        }
    });
    match result {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("furikaerukoto: {message}");
            ExitCode::FAILURE
        }
    }
}
