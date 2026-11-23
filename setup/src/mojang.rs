//! Mojang's own downloads, as the official launcher makes them: the version manifest, the
//! version's client and server jars, its libraries, its asset index and objects, and the Java
//! runtime it runs on. Everything is checked against the SHA-1 Mojang publishes.
use serde_json::Value;
use sha1::{Digest, Sha1};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MANIFEST: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const RUNTIMES: &str = "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
const OBJECTS: &str = "https://resources.download.minecraft.net";

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(60))
        .user_agent("HorizonNX2Setup/0.1")
        .build()
}

pub fn get_text(url: &str) -> Result<String, String> {
    let mut last = String::new();
    for attempt in 0..3 {
        match agent().get(url).call() {
            Ok(r) => match r.into_string() {
                Ok(v) => return Ok(v),
                Err(e) => last = format!("unreadable answer ({e})"),
            },
            Err(e) => last = e.to_string(),
        }
        std::thread::sleep(Duration::from_millis(500 * (attempt + 1)));
    }
    Err(format!("could not read {url}: {last}"))
}

fn sha1_of(path: &Path) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let mut hasher = Sha1::new();
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buffer).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Some(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

pub fn get_json(url: &str) -> Result<Value, String> {
    serde_json::from_str(&get_text(url)?).map_err(|e| format!("{url}: {e}"))
}

/// One file to fetch.
#[derive(Clone)]
pub struct Item {
    pub url: String,
    pub path: PathBuf,
    pub sha1: Option<String>,
}

/// Downloads `item` unless a file with the right SHA-1 is already there. Three tries.
fn fetch(agent: &ureq::Agent, item: &Item) -> Result<(), String> {
    if let Some(want) = &item.sha1 {
        if item.path.is_file() && sha1_of(&item.path).as_deref() == Some(want.as_str()) {
            return Ok(());
        }
    } else if item.path.is_file() {
        return Ok(());
    }
    if let Some(parent) = item.path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let temporary = item.path.with_extension("part");
    let mut last = String::new();
    for attempt in 0..3 {
        let result = (|| -> Result<(), String> {
            let response = agent.get(&item.url).call().map_err(|e| e.to_string())?;
            let mut reader = response.into_reader();
            let mut file = fs::File::create(&temporary).map_err(|e| e.to_string())?;
            let mut hasher = Sha1::new();
            let mut buffer = vec![0u8; 1 << 16];
            loop {
                let n = reader.read(&mut buffer).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                hasher.update(&buffer[..n]);
                file.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
            }
            drop(file);
            let got: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
            if let Some(want) = &item.sha1 {
                if &got != want {
                    return Err(format!("checksum mismatch ({got} instead of {want})"));
                }
            }
            fs::rename(&temporary, &item.path).map_err(|e| e.to_string())
        })();
        match result {
            Ok(()) => return Ok(()),
            Err(e) => last = e,
        }
        let _ = fs::remove_file(&temporary);
        std::thread::sleep(Duration::from_millis(700 * (attempt + 1)));
    }
    Err(format!("{}: {last}", item.url))
}

/// Downloads every item on `threads` threads; `progress(done, total)` after each.
pub fn download_all(
    items: Vec<Item>,
    threads: usize,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<(), String> {
    let total = items.len();
    let queue = Arc::new(Mutex::new(items));
    let done = Arc::new(AtomicUsize::new(0));
    let failure: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    std::thread::scope(|scope| {
        for _ in 0..threads.max(1) {
            let queue = queue.clone();
            let done = done.clone();
            let failure = failure.clone();
            scope.spawn(move || {
                let agent = agent();
                loop {
                    if failure.lock().unwrap().is_some() {
                        return;
                    }
                    let Some(item) = queue.lock().unwrap().pop() else {
                        return;
                    };
                    match fetch(&agent, &item) {
                        Ok(()) => {
                            let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                            progress(n, total);
                        }
                        Err(e) => {
                            *failure.lock().unwrap() = Some(e);
                            return;
                        }
                    }
                }
            });
        }
    });
    let failed = failure.lock().unwrap().take();
    match failed {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// What the launcher's layout needs of one Minecraft version.
pub struct Install {
    pub minecraft_dir: PathBuf,
    pub client_jar: PathBuf,
    pub server_jar: PathBuf,
    pub version_json: PathBuf,
    pub java_home: PathBuf,
}

fn library_allowed(library: &Value) -> bool {
    let Some(rules) = library.get("rules").and_then(Value::as_array) else {
        return true;
    };
    let mut allowed = false;
    for rule in rules {
        let applies = match rule.pointer("/os/name").and_then(Value::as_str) {
            None => true,
            Some(name) => name == "windows",
        };
        if applies {
            allowed = rule.get("action").and_then(Value::as_str) == Some("allow");
        }
    }
    allowed
}

fn item_from(download: &Value, path: PathBuf) -> Option<Item> {
    Some(Item {
        url: download.get("url")?.as_str()?.to_owned(),
        path,
        sha1: download.get("sha1").and_then(Value::as_str).map(str::to_owned),
    })
}

/// Fetches version `id` into `work` in the official launcher's layout.
pub fn install(
    work: &Path,
    id: &str,
    say: &dyn Fn(&str),
    progress: &(dyn Fn(&str, usize, usize) + Sync),
) -> Result<Install, String> {
    let minecraft = work.join("minecraft");
    say("reading Mojang's version list");
    let manifest = get_json(MANIFEST)?;
    let entry = manifest
        .get("versions")
        .and_then(Value::as_array)
        .and_then(|v| v.iter().find(|e| e.get("id").and_then(Value::as_str) == Some(id)))
        .ok_or_else(|| format!("Mojang's list has no version {id}"))?;
    let version_url = entry
        .get("url")
        .and_then(Value::as_str)
        .ok_or("the version entry has no address")?;
    // Kept byte for byte: Horizon checks this file against Mojang's checksum.
    let version_text = get_text(version_url)?;
    let version: Value = serde_json::from_str(&version_text).map_err(|e| e.to_string())?;

    let version_dir = minecraft.join("versions").join(id);
    fs::create_dir_all(&version_dir).map_err(|e| e.to_string())?;
    let version_json = version_dir.join(format!("{id}.json"));
    fs::write(&version_json, version_text.as_bytes()).map_err(|e| e.to_string())?;

    let mut items: Vec<Item> = Vec::new();
    let client_jar = version_dir.join(format!("{id}.jar"));
    items.push(
        item_from(
            version.pointer("/downloads/client").ok_or("no client jar listed")?,
            client_jar.clone(),
        )
        .ok_or("the client jar has no address")?,
    );
    let server_jar = work.join("server-jars").join(format!("{id}.jar"));
    items.push(
        item_from(
            version.pointer("/downloads/server").ok_or("no server jar listed")?,
            server_jar.clone(),
        )
        .ok_or("the server jar has no address")?,
    );
    for library in version
        .get("libraries")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if !library_allowed(library) {
            continue;
        }
        let Some(artifact) = library.pointer("/downloads/artifact") else {
            continue;
        };
        let Some(path) = artifact.get("path").and_then(Value::as_str) else {
            continue;
        };
        if let Some(item) = item_from(artifact, minecraft.join("libraries").join(path)) {
            items.push(item);
        }
    }
    say(&format!("downloading the game and its {} libraries", items.len() - 2));
    download_all(items, 8, &|d, t| progress("game files", d, t))?;

    // The asset index and its objects.
    let asset_index = version.get("assetIndex").ok_or("no asset index listed")?;
    let index_id = asset_index
        .get("id")
        .and_then(Value::as_str)
        .ok_or("the asset index has no id")?;
    let index_path = minecraft.join("assets/indexes").join(format!("{index_id}.json"));
    download_all(
        vec![item_from(asset_index, index_path.clone()).ok_or("the asset index has no address")?],
        1,
        &|_, _| {},
    )?;
    let index: Value =
        serde_json::from_str(&fs::read_to_string(&index_path).map_err(|e| e.to_string())?)
            .map_err(|e| format!("the asset index is unreadable: {e}"))?;
    let mut objects: Vec<Item> = Vec::new();
    for (_, object) in index
        .get("objects")
        .and_then(Value::as_object)
        .ok_or("the asset index has no objects")?
    {
        let Some(hash) = object.get("hash").and_then(Value::as_str) else {
            continue;
        };
        let prefix = &hash[..2];
        objects.push(Item {
            url: format!("{OBJECTS}/{prefix}/{hash}"),
            path: minecraft.join("assets/objects").join(prefix).join(hash),
            sha1: Some(hash.to_owned()),
        });
    }
    say(&format!("downloading {} sound, language and texture files", objects.len()));
    download_all(objects, 16, &|d, t| progress("assets", d, t))?;

    // The Java runtime this version runs on.
    let component = version
        .pointer("/javaVersion/component")
        .and_then(Value::as_str)
        .ok_or("the version names no Java runtime")?
        .to_owned();
    say(&format!("downloading Mojang's Java runtime ({component})"));
    let runtimes = get_json(RUNTIMES)?;
    let runtime_manifest_url = runtimes
        .pointer(&format!("/windows-x64/{component}/0/manifest/url"))
        .and_then(Value::as_str)
        .ok_or_else(|| format!("Mojang has no Windows Java runtime {component}"))?;
    let runtime_manifest = get_json(runtime_manifest_url)?;
    let java_home = minecraft
        .join("runtime")
        .join(&component)
        .join("windows-x64")
        .join(&component);
    let mut runtime_items: Vec<Item> = Vec::new();
    for (path, file) in runtime_manifest
        .get("files")
        .and_then(Value::as_object)
        .ok_or("the runtime manifest lists no files")?
    {
        if file.get("type").and_then(Value::as_str) != Some("file") {
            continue;
        }
        if let Some(download) = file.pointer("/downloads/raw") {
            if let Some(item) = item_from(download, java_home.join(path)) {
                runtime_items.push(item);
            }
        }
    }
    download_all(runtime_items, 8, &|d, t| progress("Java runtime", d, t))?;

    Ok(Install {
        minecraft_dir: minecraft,
        client_jar,
        server_jar,
        version_json,
        java_home,
    })
}
