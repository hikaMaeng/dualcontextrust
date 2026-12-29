use super::{hf, source_error, DataError, DataResult};
use crate::infra::database::Database;
use axum::http::StatusCode;
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{sync_channel, Receiver, SyncSender},
    sync::Mutex,
    time::Duration,
};

const PYTHON_TOKENIZER: &str = r#"
import json, sys
from tokenizers import Tokenizer
n = int(sys.stdin.buffer.readline())
t = Tokenizer.from_str(sys.stdin.buffer.read(n).decode("utf-8"))
t.no_truncation()
t.no_padding()
print("ready", flush=True)
for line in sys.stdin.buffer:
    value = json.loads(line)
    print(len(t.encode(value, add_special_tokens=False).ids) if value else 0, flush=True)
"#;

pub(in crate::api::data_admin) enum TokenCounter {
    Builtin,
    HuggingFace {
        model: String,
        process: Mutex<Option<TokenizerProcess>>,
    },
}

impl TokenCounter {
    pub(in crate::api::data_admin) async fn load(
        database: &Database,
        project: &str,
        options: &Value,
    ) -> DataResult<Self> {
        match options.pointer("/tokenizer/kind").and_then(Value::as_str) {
            None | Some("builtin") => Ok(Self::Builtin),
            Some("huggingface") => {
                let model = options["tokenizer"]["model"]
                    .as_str()
                    .unwrap_or_default()
                    .trim();
                let bytes = hf::HfClient::new(database, project)
                    .await?
                    .model_tokenizer(model)
                    .await
                    .map_err(|_| {
                        tokenizer_error("Could not download the Hugging Face tokenizer")
                    })?;
                let process = tokio::task::spawn_blocking(move || TokenizerProcess::start(&bytes))
                    .await
                    .map_err(DataError::db)?
                    .map_err(|_| tokenizer_error("Could not load the Hugging Face tokenizer"))?;
                Ok(Self::HuggingFace {
                    model: model.to_owned(),
                    process: Mutex::new(Some(process)),
                })
            }
            Some(_) => Err(tokenizer_error("Unknown tokenizer")),
        }
    }

    pub(in crate::api::data_admin) fn name(&self) -> String {
        match self {
            Self::Builtin => "Qwen3.5 BPE".into(),
            Self::HuggingFace { model, .. } => format!("huggingface:{model}"),
        }
    }

    pub(super) fn approximate(&self, embedding: &str) -> bool {
        let normalize = |name: &str| {
            let normalized = name.trim().to_lowercase();
            normalized
                .rsplit_once(':')
                .filter(|(_, tag)| !tag.contains('/'))
                .map_or_else(|| normalized.clone(), |(base, _)| base.to_string())
        };
        let embedding = normalize(embedding);
        if embedding.is_empty() {
            return true;
        }
        match self {
            Self::Builtin => {
                !['.', '_', '-']
                    .iter()
                    .any(|mark| embedding.contains(&format!("qwen3{mark}5")))
                    && !embedding.contains("qwen35")
            }
            Self::HuggingFace { model, .. } => {
                let model = normalize(model);
                model != embedding
                    && !((!model.contains('/') || !embedding.contains('/'))
                        && model.rsplit('/').next() == embedding.rsplit('/').next())
            }
        }
    }

    pub(in crate::api::data_admin) fn count(&self, text: &str) -> usize {
        match self {
            Self::Builtin => crate::tokenizer::count(text) as usize,
            Self::HuggingFace { process, .. } => {
                let count = || {
                    let mut process = process.lock().unwrap();
                    let result = process
                        .as_mut()
                        .and_then(|process| process.count(text).ok());
                    if result.is_none() {
                        *process = None;
                    }
                    result.unwrap_or_default()
                };
                if tokio::runtime::Handle::try_current()
                    .is_ok_and(|h| h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread)
                {
                    tokio::task::block_in_place(count)
                } else {
                    count()
                }
            }
        }
    }

    pub(in crate::api::data_admin) fn check(&self) -> DataResult<()> {
        if let Self::HuggingFace { process, .. } = self {
            if process.lock().unwrap().is_none() {
                return Err(tokenizer_error("Hugging Face tokenizer stopped responding"));
            }
        }
        Ok(())
    }
}

fn tokenizer_error(message: &str) -> DataError {
    source_error(StatusCode::BAD_REQUEST, "tokenizer", message)
}

pub(in crate::api::data_admin) struct TokenizerProcess {
    child: Child,
    input: SyncSender<Vec<u8>>,
    output: Receiver<String>,
}

impl TokenizerProcess {
    fn start(bytes: &[u8]) -> std::io::Result<Self> {
        let mut child =
            Command::new(std::env::var_os("DC_PYTHON").unwrap_or_else(|| "python3".into()))
                .args(["-u", "-c", PYTHON_TOKENIZER])
                .env("TOKENIZERS_PARALLELISM", "false")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?;
        let input = child
            .stdin
            .take()
            .ok_or_else(|| std::io::Error::other("stdin missing"))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| std::io::Error::other("stdout missing"))?;
        let (send, requests) = sync_channel::<Vec<u8>>(1);
        let (replies, receive) = sync_channel(1);
        let mut process = Self {
            child,
            input: send,
            output: receive,
        };
        std::thread::Builder::new()
            .name("tokenizer-io".into())
            .spawn(move || {
                let mut input = input;
                let mut output = BufReader::new(output);
                while let Ok(bytes) = requests.recv() {
                    let mut line = String::new();
                    if input.write_all(&bytes).is_err()
                        || input.flush().is_err()
                        || !matches!(output.read_line(&mut line), Ok(1..=64))
                        || replies.send(line).is_err()
                    {
                        break;
                    }
                }
            })?;
        let mut init = format!("{}\n", bytes.len()).into_bytes();
        init.extend_from_slice(bytes);
        if process.exchange(init)?.trim() != "ready" {
            return Err(std::io::Error::other("tokenizer initialization failed"));
        }
        Ok(process)
    }

    fn exchange(&mut self, bytes: Vec<u8>) -> std::io::Result<String> {
        self.input
            .try_send(bytes)
            .map_err(|_| std::io::Error::other("tokenizer unavailable"))?;
        self.output
            .recv_timeout(Duration::from_secs(30))
            .map_err(std::io::Error::other)
    }

    fn count(&mut self, text: &str) -> std::io::Result<usize> {
        let mut line = serde_json::to_vec(text)?;
        line.push(b'\n');
        self.exchange(line)?
            .trim()
            .parse()
            .map_err(std::io::Error::other)
    }
}

impl Drop for TokenizerProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
