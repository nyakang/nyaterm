//! FTP control-command parsing.
//!
//! The wire format is a verb followed by an optional space and one argument
//! that may itself contain spaces (file names do). Parsing is pure so the
//! session only decides what a command means, never how it is spelled.

/// Longest accepted control line. RFC 959 allows 512 bytes; real clients send
/// longer paths, so this stays generous while still bounding the buffer.
pub(crate) const MAX_COMMAND_LINE: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    User(String),
    Pass(String),
    Syst,
    Feat,
    Opts(String),
    Pwd,
    Cwd(String),
    Cdup,
    MakeDirectory(String),
    RemoveDirectory(String),
    Type(String),
    Mode(String),
    Stru(String),
    Pasv,
    Epsv,
    List(Option<String>),
    Nlst(Option<String>),
    Retr(String),
    Stor(String),
    Size(String),
    /// First half of a rename; the source waits for the matching [`Command::RenameTo`].
    RenameFrom(String),
    RenameTo(String),
    Delete(String),
    Noop,
    Abort,
    Quit,
    /// Active-mode commands. They are refused, never executed.
    ActiveMode(String),
    Unknown(String),
}

/// Parse one control line. The caller has already stripped the terminator.
///
/// `LIST -la` and friends are option-only invocations: their argument is not a
/// path, so the listing targets the current directory instead.
pub(crate) fn parse(line: &str) -> Command {
    let line = line.trim_end_matches(['\r', '\n']);
    let (verb, raw) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let verb = verb.to_ascii_uppercase();
    // Keep the bytes following the first separator intact for PASS.
    let argument = raw.trim_start();
    let path = || {
        if argument.is_empty() || argument.starts_with('-') {
            None
        } else {
            Some(argument.to_string())
        }
    };

    match verb.as_str() {
        "USER" => Command::User(argument.to_string()),
        "PASS" => Command::Pass(raw.to_string()),
        "SYST" => Command::Syst,
        "FEAT" => Command::Feat,
        "OPTS" => Command::Opts(argument.to_ascii_uppercase()),
        "PWD" | "XPWD" => Command::Pwd,
        "CWD" | "XCWD" => Command::Cwd(argument.to_string()),
        "CDUP" | "XCUP" => Command::Cdup,
        "MKD" | "XMKD" => Command::MakeDirectory(argument.to_string()),
        "RMD" | "XRMD" => Command::RemoveDirectory(argument.to_string()),
        "TYPE" => Command::Type(argument.to_ascii_uppercase()),
        "MODE" => Command::Mode(argument.to_ascii_uppercase()),
        "STRU" => Command::Stru(argument.to_ascii_uppercase()),
        "PASV" => Command::Pasv,
        "EPSV" => Command::Epsv,
        "LIST" => Command::List(path()),
        "NLST" => Command::Nlst(path()),
        "RETR" => Command::Retr(argument.to_string()),
        "STOR" => Command::Stor(argument.to_string()),
        "SIZE" => Command::Size(argument.to_string()),
        "RNFR" => Command::RenameFrom(argument.to_string()),
        "RNTO" => Command::RenameTo(argument.to_string()),
        "DELE" => Command::Delete(argument.to_string()),
        "NOOP" => Command::Noop,
        "ABOR" => Command::Abort,
        "QUIT" => Command::Quit,
        "PORT" | "EPRT" => Command::ActiveMode(verb),
        _ => Command::Unknown(verb),
    }
}

#[cfg(test)]
mod tests {
    use super::{Command, parse};

    #[test]
    fn verbs_are_case_insensitive_and_keep_their_argument() {
        assert_eq!(parse("user nyaterm"), Command::User("nyaterm".into()));
        assert_eq!(
            parse("PASS  spaced out "),
            Command::Pass(" spaced out ".into())
        );
        assert_eq!(parse("pWd"), Command::Pwd);
        assert_eq!(
            parse("RETR firmware image.bin"),
            Command::Retr("firmware image.bin".into())
        );
        assert_eq!(parse("retr"), Command::Retr(String::new()));
    }

    #[test]
    fn password_whitespace_after_the_first_separator_is_significant() {
        for value in ["", " ", "  ", "\ttext  ", " word", "中文 密码"] {
            assert!(
                matches!(parse(&format!("pAsS {value}\r\n")), Command::Pass(argument) if argument == value)
            );
        }
        assert!(matches!(parse("PASS"), Command::Pass(argument) if argument.is_empty()));
    }

    #[test]
    fn listing_options_are_not_treated_as_paths() {
        assert_eq!(parse("LIST"), Command::List(None));
        assert_eq!(parse("LIST -la"), Command::List(None));
        assert_eq!(
            parse("LIST  sub dir"),
            Command::List(Some("sub dir".into()))
        );
        assert_eq!(parse("NLST -a"), Command::Nlst(None));
        assert_eq!(parse("NLST logs"), Command::Nlst(Some("logs".into())));
    }

    #[test]
    fn type_mode_and_structure_arguments_are_normalized() {
        assert_eq!(parse("TYPE I"), Command::Type("I".into()));
        assert_eq!(parse("type a"), Command::Type("A".into()));
        assert_eq!(parse("MODE s"), Command::Mode("S".into()));
        assert_eq!(parse("STRU f"), Command::Stru("F".into()));
    }

    #[test]
    fn rename_and_delete_keep_the_full_file_name() {
        assert_eq!(
            parse("RNFR part file.bin"),
            Command::RenameFrom("part file.bin".into())
        );
        assert_eq!(
            parse("rnto final.bin"),
            Command::RenameTo("final.bin".into())
        );
        assert_eq!(parse("DELE old.txt"), Command::Delete("old.txt".into()));
        assert_eq!(parse("RNTO"), Command::RenameTo(String::new()));
    }

    #[test]
    fn active_mode_and_unknown_verbs_are_distinguishable() {
        assert_eq!(
            parse("PORT 127,0,0,1,4,1"),
            Command::ActiveMode("PORT".into())
        );
        assert_eq!(
            parse("EPRT |1|127.0.0.1|1025|"),
            Command::ActiveMode("EPRT".into())
        );
        assert_eq!(parse("ALLO 1024"), Command::Unknown("ALLO".into()));
        assert_eq!(parse(""), Command::Unknown(String::new()));
    }

    #[test]
    fn line_terminators_are_not_part_of_the_argument() {
        assert_eq!(parse("CWD docs\r\n"), Command::Cwd("docs".into()));
        assert_eq!(parse("QUIT\n"), Command::Quit);
    }
}
