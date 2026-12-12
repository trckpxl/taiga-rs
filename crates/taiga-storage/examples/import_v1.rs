//! Imports a Taiga v1 data directory into a new SQLite database.
//!
//! ```sh
//! cargo run -p taiga-storage --example import_v1 -- \
//!     "%APPDATA%/Taiga/data" "./taiga.sqlite"
//! ```

use std::path::PathBuf;

use taiga_storage::{Database, import_v1_directory};

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(data_dir) = args.next() else {
        eprintln!("usage: import_v1 <v1-data-dir> [output.sqlite]");
        std::process::exit(2);
    };
    let output = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("taiga.sqlite"));

    let data_dir = PathBuf::from(data_dir);
    if !data_dir.is_dir() {
        eprintln!("error: {} is not a directory", data_dir.display());
        std::process::exit(2);
    }

    let db = match Database::open(&output) {
        Ok(db) => db,
        Err(e) => {
            eprintln!("error: could not open {}: {e}", output.display());
            std::process::exit(1);
        }
    };

    match import_v1_directory(&db, &data_dir) {
        Ok(report) => {
            println!("Imported into {}:", output.display());
            println!("  anime cache entries : {}", report.anime);
            println!("  library entries     : {}", report.library);
            println!("  history items       : {}", report.history);
            println!("  queued sync events  : {}", report.queue);
            println!("  files skipped       : {}", report.skipped_files);

            // Sanity check: every library/history row should resolve to a
            // cached anime through its service ID.
            match db.verify_references() {
                Ok(issues) if issues.is_empty() => {
                    println!("  integrity           : OK (all references resolve)");
                }
                Ok(issues) => {
                    println!(
                        "  integrity           : {} unresolved reference(s)",
                        issues.len()
                    );
                    for issue in issues.iter().take(10) {
                        println!("    - {issue}");
                    }
                }
                Err(e) => eprintln!("  integrity check failed: {e}"),
            }
        }
        Err(e) => {
            eprintln!("error: import failed: {e}");
            std::process::exit(1);
        }
    }
}
