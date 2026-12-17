#[path = "compiler/po.rs"]
mod po;
use std::{
    collections::BTreeSet,
    env,
    error::Error,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

fn files(base: &Path, dir: &Path, found: &mut BTreeSet<PathBuf>) -> Result<(), Box<dyn Error>> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_symlink() {
            return Err("symlink in translation tree".into());
        }
        if path.is_dir() {
            files(base, &path, found)?;
        } else if path.extension().is_some_and(|ext| ext == "po") {
            found.insert(path.strip_prefix(base)?.to_owned());
        }
    }
    Ok(())
}
fn main() -> Result<(), Box<dyn Error>> {
    let base = Path::new("../../i18n");
    println!("cargo::rerun-if-changed={}", base.display());
    let mut inventory = None;
    let mut catalogs = Vec::new();
    for tag in ["en", "ko", "jp"] {
        let root = base.join(tag);
        let mut paths = BTreeSet::new();
        files(&root, &root, &mut paths)?;
        if paths.is_empty()
            || inventory
                .as_ref()
                .is_some_and(|expected| *expected != paths)
        {
            return Err(format!("missing or mismatched source paths in {tag}").into());
        }
        let mut all = po::Catalog::new();
        for path in &paths {
            let file = root.join(path);
            let data = po::parse(&fs::read_to_string(&file)?)
                .map_err(|err| format!("{}: {err}", file.display()))?;
            for (id, value) in data {
                if all.insert(id.clone(), value).is_some() {
                    return Err(format!("duplicate id {id} in {tag}").into());
                }
            }
        }
        inventory = Some(paths);
        catalogs.push(all);
    }
    let [english, korean, japanese]: [po::Catalog; 3] = catalogs
        .try_into()
        .map_err(|_| "expected three languages")?;
    if english.keys().ne(korean.keys()) || english.keys().ne(japanese.keys()) {
        return Err("translation keys differ".into());
    }
    let mut source = String::from(
        "fn lookup(key: &str, locale: Language) -> &'static std::ffi::CStr { match key {\n",
    );
    for (id, en) in english {
        let ko = korean.get(&id).ok_or("missing Korean")?;
        let ja = japanese.get(&id).ok_or("missing Japanese")?;
        if po::placeholders(&en) != po::placeholders(ko)
            || po::placeholders(&en) != po::placeholders(ja)
        {
            return Err(format!("format arguments differ for {id}").into());
        }
        writeln!(
            source,
            "{id:?} => match locale {{ Language::English=>c{en:?}, Language::Korean=>c{ko:?}, Language::Japanese=>c{ja:?}, }},"
        )?;
    }
    source.push_str("_ => c\"\" } }\n");
    fs::write(
        PathBuf::from(env::var("OUT_DIR")?).join("catalog.rs"),
        source,
    )?;
    Ok(())
}
