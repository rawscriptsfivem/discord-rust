use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const FILES: &[&str] = &["browser.js", "browser.css"];
const DOWNLOAD_BASE: &str =
    "https://github.com/Vendicated/Vencord/releases/download/devbuild";
const USER_AGENT: &str = "DiscordRust/0.1 (+https://github.com/Vendicated/Vencord)";
/// Re-check for newer builds at most once per day.
const MAX_AGE: Duration = Duration::from_secs(60 * 60 * 24);

pub fn dir() -> PathBuf {
    crate::app_dir().join("vencord")
}

fn path(name: &str) -> PathBuf {
    dir().join(name)
}

pub fn is_installed() -> bool {
    FILES.iter().all(|f| path(f).is_file())
}

fn file_age(p: &Path) -> Option<Duration> {
    let modified = fs::metadata(p).ok()?.modified().ok()?;
    SystemTime::now().duration_since(modified).ok()
}

fn needs_refresh() -> bool {
    if !is_installed() {
        return true;
    }
    // Refresh when browser.js is older than MAX_AGE.
    match file_age(&path("browser.js")) {
        Some(age) => age > MAX_AGE,
        None => true,
    }
}

fn download_file(name: &str) -> Result<(), String> {
    let url = format!("{DOWNLOAD_BASE}/{name}");
    let tmp = path(&format!("{name}.tmp"));
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(120))
        .user_agent(USER_AGENT)
        .build();
    let response = agent
        .get(&url)
        .call()
        .map_err(|e| format!("Download {name} fehlgeschlagen: {e}"))?;
    if !(200..300).contains(&response.status()) {
        return Err(format!(
            "Download {name} fehlgeschlagen: HTTP {}",
            response.status()
        ));
    }
    let mut reader = response.into_reader();
    let mut file = fs::File::create(&tmp).map_err(|e| format!("Temp-Datei: {e}"))?;
    std::io::copy(&mut reader, &mut file).map_err(|e| format!("Schreiben {name}: {e}"))?;
    drop(file);
    fs::rename(&tmp, path(name)).map_err(|e| format!("Installieren {name}: {e}"))?;
    Ok(())
}

/// Downloads browser.js + browser.css if missing. Optionally refreshes stale files.
pub fn ensure(force: bool) -> Result<(), String> {
    let _ = fs::create_dir_all(dir());
    if !force && is_installed() && !needs_refresh() {
        return Ok(());
    }
    // Always replace both files together so a partial update can't leave a mismatch.
    for name in FILES {
        if let Err(e) = download_file(name) {
            let _ = fs::remove_file(path(&format!("{name}.tmp")));
            // Keep existing install if a refresh fails.
            if is_installed() && !force {
                return Ok(());
            }
            return Err(e);
        }
    }
    Ok(())
}

/// Builds the document-start script: inject CSS, then run Vencord's browser build.
pub fn init_script() -> Option<String> {
    if !is_installed() {
        return None;
    }
    let js = fs::read_to_string(path("browser.js")).ok()?;
    if js.trim().is_empty() {
        return None;
    }
    let css = fs::read_to_string(path("browser.css")).unwrap_or_default();
    let css_json = serde_json::to_string(&css).unwrap_or_else(|_| "\"\"".into());

    // Standalone browser.js never resolves its extension metaReady promise, so core CSS
    // would stay empty. We inject browser.css ourselves and fill vencord-css-core when it appears.
    Some(format!(
        r#"(function(){{
  if(window.__dcrVencord)return;
  window.__dcrVencord=1;
  var css={css_json};
  function injectCss(){{
    if(!document.documentElement&&!document.head)return;
    if(!document.getElementById("dcr-vencord-css")){{
      var s=document.createElement("style");
      s.id="dcr-vencord-css";
      s.textContent=css;
      (document.documentElement||document.head).appendChild(s);
    }}
    var n=document.getElementById("vencord-css-core");
    if(n&&!n.textContent)n.textContent=css;
  }}
  injectCss();
  document.addEventListener("DOMContentLoaded",function(){{
    injectCss();
    try{{
      var root=document.querySelector("vencord-styles");
      if(root){{
        var obs=new MutationObserver(injectCss);
        obs.observe(root,{{childList:true,subtree:true}});
        setTimeout(function(){{obs.disconnect();}},15000);
      }}
    }}catch(_){{}}
  }},{{once:true}});
}})();
{js}"#
    ))
}
