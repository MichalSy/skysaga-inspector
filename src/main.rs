use skysaga_inspector::{Catalog, bpc::Archive, build_catalog};
use std::{
    env,
    ffi::OsString,
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

const HELP: &str = "Nutzung: skysaga-inspector --original <PFAD> [--reference <PFAD>] [--json]\n         skysaga-inspector bpc-levels <Originalordner>";

#[derive(Default)]
struct Options {
    original: Option<PathBuf>,
    reference: Option<PathBuf>,
    json: bool,
}

fn parse(mut args: impl Iterator<Item = OsString>) -> Result<Option<Options>, String> {
    let mut options = Options::default();
    let mut format_given = false;
    while let Some(arg) = args.next() {
        let arg = arg.to_str().ok_or("Option ist kein gültiger Text")?;
        match arg {
            "--help" | "-h" => return Ok(None),
            "--original" | "--reference" => {
                let path = args
                    .next()
                    .filter(|p| !p.is_empty() && !p.to_str().is_some_and(|p| p.starts_with("--")))
                    .ok_or_else(|| format!("Pfad für {arg} fehlt"))?;
                let field = if arg == "--original" {
                    &mut options.original
                } else {
                    &mut options.reference
                };
                if field.replace(path.into()).is_some() {
                    return Err(format!("{arg} ist mehrfach angegeben"));
                }
            }
            "--json" | "--format" => {
                if format_given {
                    return Err("Ausgabeformat ist mehrfach angegeben".into());
                }
                format_given = true;
                options.json = if arg == "--json" {
                    true
                } else {
                    match args.next().as_deref().and_then(|value| value.to_str()) {
                        Some("json") => true,
                        Some("text") => false,
                        _ => return Err("--format erwartet text oder json".into()),
                    }
                };
            }
            _ => return Err(format!("Unbekannte Option: {arg:?}")),
        }
    }
    if options.original.is_none() {
        return Err("--original <PFAD> fehlt".into());
    }
    Ok(Some(options))
}

fn text(out: &mut impl Write, catalog: &Catalog) -> io::Result<()> {
    writeln!(
        out,
        "SkySaga-Originalbuild: {}",
        catalog
            .build
            .map_or_else(|| "unbekannt".into(), |build| build.to_string())
    )?;
    writeln!(
        out,
        "{} Einträge; {} Diagnosen",
        catalog.assets.len(),
        catalog.diagnostics.len()
    )?;
    for asset in &catalog.assets {
        let source = &asset.source;
        write!(
            out,
            "{:?} {:?} {:?} [{:?} {:?} {}",
            asset.kind,
            asset.status,
            asset.name,
            source.kind,
            source.path,
            source
                .build
                .map_or_else(|| "unbekannt".into(), |build| build.to_string())
        )?;
        if let Some(pointer) = &source.pointer {
            write!(out, " {pointer:?}")?;
        }
        if let Some(size) = asset.size_bytes {
            write!(out, "; {size} Byte")?;
        }
        writeln!(out, "]")?;
        for reference in &asset.references {
            write!(
                out,
                "  {:?} -> {:?} {:?}: {:?}",
                reference.pointer, reference.target_kind, reference.target_key, reference.status
            )?;
            if !reference.target_ids.is_empty() {
                write!(out, " {:?}", reference.target_ids)?;
            }
            writeln!(out)?;
        }
    }
    for diagnostic in &catalog.diagnostics {
        writeln!(
            out,
            "Diagnose [{:?} {:?} {:?}]: {:?}",
            diagnostic.source.kind,
            diagnostic.source.path,
            diagnostic.source.pointer,
            diagnostic.message
        )?;
    }
    Ok(())
}

fn print(out: &mut impl Write, options: Option<Options>) -> io::Result<()> {
    let Some(options) = options else {
        writeln!(out, "{HELP}")?;
        writeln!(out, "BPC-Index: skysaga-inspector bpc-index <DATEI.bpc>")?;
        writeln!(
            out,
            "Sprachtabelle: skysaga-inspector bpc-text <DATEI.bpc> <EINTRAGSNUMMER>"
        )?;
        writeln!(
            out,
            "Original: Installations- oder Client-Verzeichnis. Lesbare BPC-v6-Sprachtabellen werden katalogisiert (gegen Build 36731 geprüft)."
        )?;
        writeln!(
            out,
            "Referenz: optionale Wurzel des C#-Referenzprojekts für Build 36731."
        )?;
        writeln!(
            out,
            "Ausgabe: Text (Standard), --json oder --format <text|json>."
        )?;
        return out.flush();
    };
    let catalog = build_catalog(
        options.original.as_deref().expect("Originalwurzel geprüft"),
        options.reference.as_deref(),
    )?;
    if options.json {
        serde_json::to_writer(&mut *out, &catalog).map_err(io::Error::from)?;
        writeln!(out)?;
    } else {
        text(out, &catalog)?;
    }
    out.flush()
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1).peekable();
    if matches!(
        args.peek().and_then(|a| a.to_str()),
        Some("bpc-index" | "bpc-text" | "bpc-levels")
    ) {
        let command = args.next().unwrap();
        let result = print_bpc(
            &mut io::BufWriter::new(io::stdout().lock()),
            command.to_str().unwrap(),
            args,
        );
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("BPC konnte nicht gelesen werden: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let options = match parse(args) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            eprintln!("{HELP}");
            return ExitCode::from(2);
        }
    };
    let mut out = io::BufWriter::new(io::stdout().lock());
    match print(&mut out, options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Katalog konnte nicht ausgegeben werden: {error}");
            ExitCode::FAILURE
        }
    }
}

fn print_bpc(
    out: &mut impl Write,
    command: &str,
    mut args: impl Iterator<Item = OsString>,
) -> io::Result<()> {
    let invalid = |message| io::Error::new(io::ErrorKind::InvalidInput, message);
    let path = args
        .next()
        .map(PathBuf::from)
        .ok_or_else(|| invalid("BPC-Pfad fehlt"))?;
    let row = if command == "bpc-text" {
        Some(
            args.next()
                .and_then(|s| s.to_str()?.parse::<usize>().ok())
                .ok_or_else(|| invalid("Erwartet eine BPC-Eintragsnummer"))?,
        )
    } else {
        None
    };
    if args.next().is_some() {
        return Err(invalid("Zu viele BPC-Argumente"));
    }
    if command == "bpc-levels" {
        let report = skysaga_inspector::levels::read(&path)?;
        serde_json::to_writer(&mut *out, &report)?;
        writeln!(out)?;
        return out.flush();
    }
    let mut archive = Archive::open(&path)?;
    let value = match row {
        Some(row) => serde_json::json!({"entry":row,"strings":archive.read_text(row)?}),
        None => serde_json::json!({"header":archive.header,"entries":archive.entries}),
    };
    serde_json::to_writer(&mut *out, &value).map_err(io::Error::from)?;
    writeln!(out)?;
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options() {
        let parse = |args: &[&str]| super::parse(args.iter().map(OsString::from));
        let options = parse(&[
            "--original",
            "mein Client",
            "--reference",
            "ref",
            "--format",
            "json",
        ])
        .unwrap()
        .unwrap();
        assert_eq!(options.original, Some("mein Client".into()));
        assert_eq!(options.reference, Some("ref".into()));
        assert!(options.json);
        assert!(parse(&["--help"]).unwrap().is_none());
        assert!(parse(&["--original", "--json"]).is_err());
        assert!(parse(&["--original", "game", "--format", "text", "--json"]).is_err());
    }
}
