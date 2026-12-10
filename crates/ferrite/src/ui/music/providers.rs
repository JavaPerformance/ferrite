//! Single-turn hosted AI requests for the Music Studio. Credentials are separate
//! from settings and are attached only to a provider's fixed HTTPS origin.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;
use ureq::http::HeaderValue;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Hosted {
    Anthropic,
    OpenAi,
    Gemini,
    Mistral,
    Xai,
    DeepSeek,
    Groq,
}

impl Hosted {
    pub(super) const ALL: [Self; 7] =
        [Self::Anthropic, Self::OpenAi, Self::Gemini, Self::Mistral, Self::Xai, Self::DeepSeek, Self::Groq];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Anthropic => "Anthropic",
            Self::OpenAi => "OpenAI",
            Self::Gemini => "Google Gemini",
            Self::Mistral => "Mistral",
            Self::Xai => "xAI",
            Self::DeepSeek => "DeepSeek",
            Self::Groq => "Groq",
        }
    }

    pub(crate) fn default_model(self) -> &'static str {
        match self {
            Self::Anthropic => "claude-sonnet-5-5",
            Self::OpenAi => "gpt-4.1-mini",
            Self::Gemini => "gemini-2.5-flash",
            Self::Mistral => "mistral-small-latest",
            Self::Xai => "grok-4-1-fast-non-reasoning",
            Self::DeepSeek => "deepseek-chat",
            Self::Groq => "llama-3.3-70b-versatile",
        }
    }

    /// Whether this route can send images. Groq includes both text-only and multimodal families.
    pub(super) fn supports_images(self, model: &str) -> bool {
        match self {
            Self::DeepSeek => false,
            Self::Groq => {
                let id = model.rsplit('/').next().unwrap_or_default().to_ascii_lowercase();
                id.starts_with("llama-4-scout-") || id.starts_with("llama-4-maverick-") || id.contains("vision")
            }
            _ => true,
        }
    }

    pub(crate) fn env_var(self) -> &'static str {
        match self {
            Self::Anthropic => "ANTHROPIC_API_KEY",
            Self::OpenAi => "OPENAI_API_KEY",
            Self::Gemini => "GEMINI_API_KEY",
            Self::Mistral => "MISTRAL_API_KEY",
            Self::Xai => "XAI_API_KEY",
            Self::DeepSeek => "DEEPSEEK_API_KEY",
            Self::Groq => "GROQ_API_KEY",
        }
    }

    #[cfg(feature = "ai")]
    fn keyring(self) -> Result<keyring::Entry, String> {
        let account = match self {
            Self::Anthropic => "anthropic-api-key",
            Self::OpenAi => "openai-api-key",
            Self::Gemini => "gemini-api-key",
            Self::Mistral => "mistral-api-key",
            Self::Xai => "xai-api-key",
            Self::DeepSeek => "deepseek-api-key",
            Self::Groq => "groq-api-key",
        };
        keyring::Entry::new("ferrite", account).map_err(|_| "Could not open the OS keyring.".into())
    }

    pub(crate) fn resolve_key(self, session: &str) -> Result<String, String> {
        if !session.trim().is_empty() {
            return Ok(session.trim().to_owned());
        }
        let from_env = |name| std::env::var(name).ok().filter(|s| !s.trim().is_empty());
        if let Some(key) =
            from_env(self.env_var()).or_else(|| if self == Self::Gemini { from_env("GOOGLE_API_KEY") } else { None })
        {
            return Ok(key.trim().to_owned());
        }
        #[cfg(feature = "ai")]
        {
            let key = if self == Self::Anthropic {
                crate::designer::keyring_key()
            } else {
                self.keyring()?.get_password().ok()
            };
            if let Some(key) = key.filter(|s| !s.trim().is_empty()) {
                return Ok(key.trim().to_owned());
            }
        }
        Err(format!("Enter a {} API key or set {}.", self.label(), self.env_var()))
    }

    /// Save an explicitly supplied key, or forget the provider's saved key.
    #[cfg(feature = "ai")]
    pub(crate) fn store_key(self, key: Option<&str>) -> Result<(), String> {
        let key = key.map(str::trim);
        if key == Some("") {
            return Err("Enter an API key before saving it.".into());
        }
        if self == Self::Anthropic {
            return crate::designer::store_keyring_key(key).map_err(|_| "Could not update the OS keyring.".into());
        }
        let entry = self.keyring()?;
        match key {
            Some(key) => entry.set_password(key).map_err(|_| "Could not save this key in the OS keyring.".into()),
            None => match entry.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(_) => Err("Could not remove this key from the OS keyring.".into()),
            },
        }
    }

    #[cfg(not(feature = "ai"))]
    pub(crate) fn store_key(self, _key: Option<&str>) -> Result<(), String> {
        Err("This build has no OS keyring support. Use a session key or environment variable.".into())
    }

    pub(crate) fn endpoint(self, model: &str) -> Result<String, String> {
        if model.trim().is_empty() {
            return Err("Enter a model name.".into());
        }
        Ok(match self {
            Self::Anthropic => "https://api.anthropic.com/v1/messages",
            Self::OpenAi => "https://api.openai.com/v1/chat/completions",
            Self::Mistral => "https://api.mistral.ai/v1/chat/completions",
            Self::Xai => "https://api.x.ai/v1/chat/completions",
            Self::DeepSeek => "https://api.deepseek.com/chat/completions",
            Self::Groq => "https://api.groq.com/openai/v1/chat/completions",
            Self::Gemini => {
                // This API places the model in its path. Accept exactly one model ID.
                let id = model.strip_prefix("models/").unwrap_or(model);
                if id.is_empty()
                    || !id.starts_with(|c: char| c.is_ascii_alphanumeric())
                    || !id.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                {
                    return Err("Enter a Gemini model ID such as gemini-2.5-flash.".into());
                }
                return Ok(format!("https://generativelanguage.googleapis.com/v1beta/models/{id}:generateContent"));
            }
        }
        .to_owned())
    }

    fn auth_header(self, key: &str) -> Result<(&'static str, HeaderValue), String> {
        let key = key.trim();
        if key.is_empty() || key.chars().any(char::is_control) {
            return Err("Enter a valid API key.".into());
        }
        let (name, value) = match self {
            Self::Anthropic => ("x-api-key", HeaderValue::from_str(key)),
            Self::Gemini => ("x-goog-api-key", HeaderValue::from_str(key)),
            _ => ("authorization", HeaderValue::from_str(&format!("Bearer {key}"))),
        };
        let mut value = value.map_err(|_| "Enter a valid API key.")?;
        value.set_sensitive(true);
        Ok((name, value))
    }

    fn body(self, model: &str, prompt: &str, png: Option<&[u8]>) -> Result<Value, String> {
        if prompt.trim().is_empty() {
            return Err("Enter a request for the model.".into());
        }
        if png.is_some() && !self.supports_images(model) {
            return Err(format!(
                "Choose an image-capable model or provider to attach a screenshot. The selected {} model is text only.",
                self.label()
            ));
        }
        if png.is_some_and(|p| p.len() > 4 * 1024 * 1024 || !p.starts_with(b"\x89PNG\r\n\x1a\n")) {
            return Err("The screenshot must be a PNG of at most 4 MiB.".into());
        }
        let image = png.map(crate::release::inlay::base64);
        Ok(match self {
            Self::Anthropic => {
                let mut parts = Vec::new();
                if let Some(data) = image {
                    parts.push(json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":data}}));
                }
                parts.push(json!({"type":"text","text":prompt}));
                json!({"model":model,"max_tokens":8192,"messages":[{"role":"user","content":parts}]})
            }
            Self::Gemini => {
                let mut parts = Vec::new();
                if let Some(data) = image {
                    parts.push(json!({"inlineData":{"mimeType":"image/png","data":data}}));
                }
                parts.push(json!({"text":prompt}));
                json!({"contents":[{"role":"user","parts":parts}],"generationConfig":{"maxOutputTokens":8192}})
            }
            _ => {
                let content = if let Some(data) = image {
                    json!([{"type":"text","text":prompt}, {"type":"image_url","image_url":{"url":format!("data:image/png;base64,{data}")}}])
                } else {
                    json!(prompt)
                };
                let mut body = json!({"model":model,"messages":[{"role":"user","content":content}]});
                let limit = if self == Self::OpenAi { "max_completion_tokens" } else { "max_tokens" };
                body[limit] = json!(8192);
                body
            }
        })
    }

    fn answer(self, reply: &Value) -> Result<String, String> {
        let text = match self {
            Self::Anthropic => join_text(&reply["content"], |v| v["type"] == "text"),
            Self::Gemini => join_text(&reply["candidates"][0]["content"]["parts"], |v| v["thought"] != true),
            _ => reply["choices"][0]["message"]["content"].as_str().unwrap_or_default().to_owned(),
        };
        if text.trim().is_empty() { Err(format!("{} returned no generated text.", self.label())) } else { Ok(text) }
    }
}

fn join_text(parts: &Value, include: impl Fn(&Value) -> bool) -> String {
    parts
        .as_array()
        .into_iter()
        .flatten()
        .filter(|part| include(part))
        .filter_map(|part| part["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn request(
    backend: Hosted,
    model: &str,
    key: String,
    prompt: &str,
    screenshot_png: Option<&[u8]>,
) -> Result<String, String> {
    let model = model.trim();
    let url = backend.endpoint(model)?;
    let body = backend.body(model, prompt, screenshot_png)?;
    let reply = send(backend, backend.label(), &url, &key, body)?;
    backend.answer(&reply)
}

/// Only explicit HTTPS bases without embedded credentials are eligible for a custom key.
/// A full chat/completions endpoint is also accepted for gateways that display it that way.
pub(super) fn custom_endpoint(base: &str) -> Result<String, String> {
    let base = base.trim();
    let error = "Enter an HTTPS API base URL without credentials, a query or a fragment.";
    if base.contains(['?', '#', '\\']) {
        return Err(error.into());
    }
    let uri: ureq::http::Uri = base.parse().map_err(|_| error)?;
    let authority = uri.authority().ok_or(error)?;
    if uri.scheme() != Some(&ureq::http::uri::Scheme::HTTPS)
        || authority.host().is_empty()
        || authority.as_str().contains(['@', '%'])
        || (authority.host() != authority.as_str() && authority.port_u16().is_none())
    {
        return Err(error.into());
    }
    let path = uri.path().trim_end_matches('/');
    let suffix = if path.ends_with("/chat/completions") { "" } else { "/chat/completions" };
    Ok(format!("https://{authority}{path}{suffix}"))
}

/// Custom keys always come directly from the custom endpoint's session field.
pub(super) fn custom_request(
    base: &str,
    model: &str,
    key: String,
    prompt: &str,
    screenshot_png: Option<&[u8]>,
) -> Result<String, String> {
    let url = custom_endpoint(base)?;
    let model = model.trim();
    if model.is_empty() {
        return Err("Enter a model name.".into());
    }
    let mut body = Hosted::OpenAi.body(model, prompt, screenshot_png)?;
    // Older OpenAI-compatible servers only accept the original chat token limit.
    if let Some(object) = body.as_object_mut() {
        object.remove("max_completion_tokens");
        object.insert("max_tokens".into(), json!(8192));
    }
    let reply = send(Hosted::OpenAi, "The custom endpoint", &url, &key, body)?;
    let text = reply["choices"][0]["message"]["content"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or("The custom endpoint returned no generated text.")?;
    Ok(text.to_owned())
}

pub(super) fn local_request(port: u16, model: &str, prompt: &str, png: Option<&[u8]>) -> Result<String, String> {
    if model.trim().is_empty() { return Err("Select a local model in the AI Designer.".into()); }
    let mut body = Hosted::OpenAi.body(model, prompt, png)?;
    if let Some(obj) = body.as_object_mut() { obj.remove("max_completion_tokens"); }
    let agent = ureq::Agent::config_builder().proxy(None).max_redirects(0)
        .timeout_global(Some(Duration::from_secs(150))).build().new_agent();
    let mut res = agent.post(format!("http://127.0.0.1:{port}/v1/chat/completions"))
        .header("content-type","application/json").send(body.to_string().as_bytes())
        .map_err(|_| format!("Local model request failed. Check the server and model on port {port}."))?;
    if !res.status().is_success() { return Err("Local model server rejected the request.".into()); }
    let raw = res.body_mut().with_config().limit(2 * 1024 * 1024).read_to_string().map_err(|_| "Could not read the model response.")?;
    Hosted::OpenAi.answer(&serde_json::from_str(&raw).map_err(|_| "Invalid local model response.")?)
}

fn send(backend: Hosted, label: &str, url: &str, key: &str, body: Value) -> Result<Value, String> {
    let (name, value) = backend.auth_header(key)?;
    let agent = ureq::Agent::config_builder()
        .https_only(true)
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(150)))
        .build()
        .new_agent();
    let mut request = agent.post(url).header("content-type", "application/json").header(name, value);
    if backend == Hosted::Anthropic {
        request = request.header("anthropic-version", "2023-06-01");
    }
    // Neither request headers nor provider error bodies belong in UI errors.
    let mut response = request.send(body.to_string().as_bytes()).map_err(|e| match e {
        ureq::Error::StatusCode(code) => match code {
            401 | 403 => format!("{} rejected the API key or model access (HTTP {code}).", label),
            429 => format!("{} reported a quota or rate limit (HTTP 429).", label),
            _ => format!("{} rejected the request (HTTP {code}). Check the model name and account permissions.", label),
        },
        _ => format!("Could not reach {} over HTTPS.", label),
    })?;
    if !response.status().is_success() {
        return Err(format!("{} did not accept the request (HTTP {}).", label, response.status().as_u16()));
    }
    let raw = response
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_to_string()
        .map_err(|_| format!("Could not read the {} response.", label))?;
    let reply: Value = serde_json::from_str(&raw).map_err(|_| format!("{} returned invalid JSON.", label))?;
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_sensitive_headers_and_stay_out_of_urls_and_bodies() {
        for backend in Hosted::ALL {
            let model = backend.default_model();
            let (name, value) = backend.auth_header("dummy-fixture-key").unwrap();
            assert!(value.is_sensitive());
            assert_eq!(
                name,
                match backend {
                    Hosted::Anthropic => "x-api-key",
                    Hosted::Gemini => "x-goog-api-key",
                    _ => "authorization",
                }
            );
            let endpoint = backend.endpoint(model).unwrap();
            assert!(endpoint.starts_with("https://"));
            assert!(!endpoint.contains("dummy-fixture-key"));
            assert!(!backend.body(model, "Write music", None).unwrap().to_string().contains("dummy-fixture-key"));
        }
        assert!(Hosted::Gemini.endpoint("model?key=bad").is_err());
        assert!(Hosted::Gemini.endpoint("../other").is_err());
        assert!(Hosted::OpenAi.auth_header("x\nBad: header").is_err());
    }

    #[test]
    fn custom_endpoints_are_https_and_explicitly_scoped() {
        assert_eq!(
            custom_endpoint("https://example.org/gateway/v1/").unwrap(),
            "https://example.org/gateway/v1/chat/completions"
        );
        assert_eq!(
            custom_endpoint("https://example.org:9000/v1/chat/completions").unwrap(),
            "https://example.org:9000/v1/chat/completions"
        );
        for base in [
            "http://example.org/v1",
            "localhost/v1",
            "https://user:pass@example.org",
            "https://example.org/v1?key=anything",
            "https://example.org/v1#fragment",
            "https://example.org\\@elsewhere.test",
            "https://a%40b.example/v1",
            "https://example.org:invalid/v1",
        ] {
            assert!(custom_endpoint(base).is_err(), "{base}");
        }
        assert!(custom_request("https://example.org/v1", "model", String::new(), "a tune", None).is_err());
    }

    #[test]
    fn screenshot_requests_have_the_right_shape_for_each_api() {
        let png = b"\x89PNG\r\n\x1a\nfixture";
        let anth = Hosted::Anthropic.body("model", "listen", Some(png)).unwrap();
        assert_eq!(anth["messages"][0]["content"][0]["source"]["media_type"], "image/png");
        let gemini = Hosted::Gemini.body("model", "listen", Some(png)).unwrap();
        assert!(gemini["contents"][0]["parts"][0]["inlineData"]["data"].as_str().unwrap().starts_with("iVBORw0K"));
        for b in [Hosted::OpenAi, Hosted::Mistral, Hosted::Xai] {
            let body = b.body("model", "listen", Some(png)).unwrap();
            assert!(
                body["messages"][0]["content"][1]["image_url"]["url"]
                    .as_str()
                    .unwrap()
                    .starts_with("data:image/png;base64,")
            );
        }
        assert!(Hosted::DeepSeek.body("model", "listen", Some(png)).is_err());
        assert!(Hosted::Groq.body(Hosted::Groq.default_model(), "listen", Some(png)).is_err());
        let scout = Hosted::Groq.body("meta-llama/llama-4-scout-17b-16e-instruct", "listen", Some(png)).unwrap();
        assert!(
            scout["messages"][0]["content"][1]["image_url"]["url"].as_str().unwrap().starts_with("data:image/png;")
        );
        assert_eq!(Hosted::Groq.body("model", "listen", None).unwrap()["messages"][0]["content"], "listen");
    }

    #[test]
    fn replies_return_only_the_assistants_answer() {
        assert_eq!(
            Hosted::Anthropic
                .answer(&json!({"content":[{"type":"thinking","thinking":"internal"},{"type":"text","text":"Tune"}]}))
                .unwrap(),
            "Tune"
        );
        assert_eq!(
            Hosted::Gemini
                .answer(
                    &json!({"candidates":[{"content":{"parts":[{"thought":true,"text":"internal"},{"text":"Tune"}]}}]})
                )
                .unwrap(),
            "Tune"
        );
        assert_eq!(
            Hosted::OpenAi
                .answer(&json!({"choices":[{"message":{"reasoning_content":"internal","content":"Tune"}}]}))
                .unwrap(),
            "Tune"
        );
        assert!(Hosted::Groq.answer(&json!({"error":"example"})).is_err());
    }
}
