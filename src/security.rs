use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2Settings4, ICoreWebView2Settings8,
};
use windows_core::Interface;
use wry::{WebView, WebViewExtWindows};

pub fn ipc_allowed(uri: &str) -> bool {
    let Some(rest) = uri.strip_prefix("https://") else {
        return false;
    };
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .split(':')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    host == "discord.com" || host.ends_with(".discord.com")
}

pub fn harden_webview(webview: &WebView) {
    unsafe {
        let Ok(settings) = webview.webview().Settings() else {
            return;
        };
        let _ = settings.SetAreDevToolsEnabled(cfg!(debug_assertions));
        let _ = settings.SetAreHostObjectsAllowed(false);
        let _ = settings.SetIsStatusBarEnabled(false);
        if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
            let _ = s4.SetIsPasswordAutosaveEnabled(false);
            let _ = s4.SetIsGeneralAutofillEnabled(false);
        }
        if let Ok(s8) = settings.cast::<ICoreWebView2Settings8>() {
            // smartscreen back on, wry turns it off by default
            let _ = s8.SetIsReputationCheckingRequired(true);
        }
    }
}
