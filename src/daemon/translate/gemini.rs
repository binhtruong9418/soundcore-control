use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value as Json, json};
use tokio::{
    net::TcpStream,
    sync::mpsc,
    time::{Duration, timeout},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream,
    tungstenite::{Message, protocol::frame::coding::CloseCode},
};

const ENDPOINT: &str = "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";
const MODEL: &str = "models/gemini-4-live-translate";

pub struct Connection {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
}

pub enum End {
    Reconnect,
    InputClosed,
}

pub async fn connect(key: &str, language: &str) -> Result<Connection> {
    // Never log this URL: it holds the key.
    let (mut socket, _) = timeout(
        Duration::from_secs(15),
        tokio_tungstenite::connect_async(format!("{ENDPOINT}?key={key}")),
    )
    .await
    .context("Gemini did not answer")?
    .map_err(|error| anyhow!("could not connect to Gemini: {}", describe(&error)))?;
    socket
        .send(Message::text(setup(language).to_string()))
        .await
        .context("could not start the translation")?;
    loop {
        let message = timeout(Duration::from_secs(15), socket.next())
            .await
            .context("Gemini did not start the translation")?;
        match message {
            Some(Ok(Message::Close(frame))) => bail!("{}", closed(frame.as_ref())),
            Some(Ok(message)) => {
                if parse(&message).is_some_and(|reply| reply["setupComplete"].is_object()) {
                    return Ok(Connection { socket });
                }
            }
            Some(Err(error)) => bail!("Gemini closed the connection: {}", describe(&error)),
            None => bail!("Gemini closed the connection"),
        }
    }
}

impl Connection {
    pub async fn run(
        mut self,
        input: &mut mpsc::Receiver<Vec<u8>>,
        output: &mpsc::UnboundedSender<Vec<u8>>,
    ) -> Result<End> {
        loop {
            tokio::select! {
                chunk = input.recv() => {
                    let Some(chunk) = chunk else {
                        let _ = self.socket.close(None).await;
                        return Ok(End::InputClosed);
                    };
                    self.socket
                        .send(Message::text(audio(&chunk).to_string()))
                        .await
                        .map_err(|error| anyhow!("lost the connection to Gemini: {}", describe(&error)))?;
                }
                message = self.socket.next() => match message {
                    Some(Ok(Message::Close(frame))) => {
                        return match frame.as_ref().map(|frame| frame.code) {
                            None | Some(CloseCode::Normal | CloseCode::Away | CloseCode::Abnormal) => {
                                Ok(End::Reconnect)
                            }
                            Some(_) => Err(anyhow!("{}", closed(frame.as_ref()))),
                        };
                    }
                    Some(Ok(message)) => {
                        let Some(reply) = parse(&message) else { continue };
                        for speech in speech(&reply) {
                            let _ = output.send(speech);
                        }
                        if reply["goAway"].is_object() {
                            return Ok(End::Reconnect);
                        }
                    }
                    Some(Err(_)) | None => return Ok(End::Reconnect),
                },
            }
        }
    }
}

fn setup(language: &str) -> Json {
    json!({
        "setup": {
            "model": MODEL,
            "generationConfig": {
                "responseModalities": ["AUDIO"],
                "translationConfig": {
                    "targetLanguageCode": language,
                    "echoTargetLanguage": false,
                },
            },
        },
    })
}

fn audio(chunk: &[u8]) -> Json {
    json!({
        "realtimeInput": {
            "audio": { "data": STANDARD.encode(chunk), "mimeType": "audio/pcm;rate=16000" },
        },
    })
}

/// JSON arrives in text or binary frames.
fn parse(message: &Message) -> Option<Json> {
    match message {
        Message::Text(text) => serde_json::from_str(text).ok(),
        Message::Binary(bytes) => serde_json::from_slice(bytes).ok(),
        _ => None,
    }
}

fn speech(reply: &Json) -> impl Iterator<Item = Vec<u8>> + '_ {
    reply["serverContent"]["modelTurn"]["parts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| STANDARD.decode(part["inlineData"]["data"].as_str()?).ok())
}

fn closed(frame: Option<&tokio_tungstenite::tungstenite::protocol::CloseFrame>) -> String {
    match frame
        .map(|frame| frame.reason.as_str())
        .filter(|reason| !reason.is_empty())
    {
        Some(reason) if reason.contains("API key") => "Gemini rejected the API key".to_owned(),
        Some(reason) if reason.contains("quota") || reason.contains("exhausted") => {
            "Gemini is limiting requests; try again later".to_owned()
        }
        Some(reason) => format!("Gemini stopped the translation: {reason}"),
        None => "Gemini closed the connection".to_owned(),
    }
}

/// Without the request URL, which holds the key.
fn describe(error: &tokio_tungstenite::tungstenite::Error) -> String {
    use tokio_tungstenite::tungstenite::Error;
    match error {
        Error::Http(response) => format!("HTTP {}", response.status()),
        Error::Io(error) => error.to_string(),
        Error::Tls(error) => error.to_string(),
        Error::ConnectionClosed | Error::AlreadyClosed => "connection closed".to_owned(),
        _ => "protocol error".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_setup_and_audio_messages() {
        let setup = setup("vi");
        assert_eq!(setup["setup"]["model"], MODEL);
        let translation = &setup["setup"]["generationConfig"]["translationConfig"];
        assert_eq!(translation["targetLanguageCode"], "vi");
        assert_eq!(translation["echoTargetLanguage"], false);
        let audio = audio(&[1, 2, 3]);
        assert_eq!(audio["realtimeInput"]["audio"]["data"], "AQID");
        assert_eq!(
            audio["realtimeInput"]["audio"]["mimeType"],
            "audio/pcm;rate=16000"
        );
    }

    #[test]
    fn reads_translated_speech_from_text_and_binary_frames() {
        let reply = r#"{"serverContent":{"modelTurn":{"parts":[
            {"inlineData":{"mimeType":"audio/pcm;rate=24000","data":"AQID"}},{"text":"ignored"}]}}}"#;
        for message in [
            Message::text(reply),
            Message::binary(reply.as_bytes().to_vec()),
        ] {
            let parsed = parse(&message).unwrap();
            assert_eq!(speech(&parsed).collect::<Vec<_>>(), vec![vec![1, 2, 3]]);
        }
        assert!(
            parse(&Message::text(r#"{"setupComplete":{}}"#)).unwrap()["setupComplete"].is_object()
        );
    }

    #[tokio::test]
    #[ignore = "connects to Gemini"]
    async fn reports_a_rejected_key() {
        let error = connect("not-a-key", "vi").await.err().unwrap().to_string();
        assert!(!error.contains("not-a-key"), "{error}");
        println!("{error}");
    }

    /// `GEMINI_TEST_KEY=… GEMINI_TEST_AUDIO=<16 kHz mono s16le> [GEMINI_TEST_OUT=<file>]`
    #[tokio::test]
    #[ignore = "uses a Gemini API key"]
    async fn translates_speech() {
        let key = std::env::var("GEMINI_TEST_KEY").unwrap();
        let speech_in = std::fs::read(std::env::var("GEMINI_TEST_AUDIO").unwrap()).unwrap();
        let connection = connect(&key, "vi").await.unwrap();
        let (chunks_tx, mut chunks) = mpsc::channel(20);
        let (speech_tx, mut speech_out) = mpsc::unbounded_channel::<Vec<u8>>();
        let start = tokio::time::Instant::now();
        tokio::spawn(async move {
            for chunk in speech_in.chunks(3200) {
                chunks_tx.send(chunk.to_vec()).await.unwrap();
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        });
        // Simulates real-time playback to show how far the spoken translation falls behind.
        let collector = tokio::spawn(async move {
            let (mut translated, mut playing_until, mut report) = (Vec::new(), 0.0_f32, 10.0);
            while let Some(pcm) = speech_out.recv().await {
                let now = start.elapsed().as_secs_f32();
                #[expect(clippy::cast_precision_loss, reason = "a duration in seconds")]
                let length = pcm.len() as f32 / 48_000.0;
                if translated.is_empty() {
                    println!("first speech after {now:.1} s");
                }
                playing_until = playing_until.max(now) + length;
                if now >= report {
                    println!(
                        "at {now:.0} s: {:.1} s of speech waiting",
                        playing_until - now
                    );
                    report += 10.0;
                }
                translated.extend(pcm);
            }
            translated
        });
        connection.run(&mut chunks, &speech_tx).await.unwrap();
        drop(speech_tx);
        let translated = collector.await.unwrap();
        #[expect(clippy::cast_precision_loss, reason = "a duration in seconds")]
        let seconds = translated.len() as f32 / 48_000.0;
        println!("translated speech: {seconds:.1} s");
        if let Ok(path) = std::env::var("GEMINI_TEST_OUT") {
            std::fs::write(path, &translated).unwrap();
        }
        assert!(seconds > 1.0);
    }
}
