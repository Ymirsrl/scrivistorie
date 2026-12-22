//! The ACP engine, tested with the fake agent (`cs-ai-agente-finto`) and the MCP server over
//! HTTP.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::body::Bytes;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::Router;
use cs_ai::acp::MotoreAcp;
use cs_ai::mcp::{rispondi_http, RegistroMcp, Titolare};
use cs_ai::strumenti::{definizioni, istruzioni};
use cs_ai::{
    Agente, Azioni, ErroreMotore, Esecutore, Evento, Limiti, MessaggioModello, MotivoFine, Motore, Richiesta,
    RisultatoStrumento, Ruolo, StatoStrumento,
};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// An executor that records every call as `(name, args)` for the tests to inspect and
/// returns a plain success.
#[derive(Default)]
struct Registra(Mutex<Vec<(String, Value)>>);

#[async_trait]
impl Esecutore for Registra {
    /// Records every call as `(name, args)` and returns a plain success.
    async fn esegui(&self, nome: &str, a: Value) -> RisultatoStrumento {
        self.0.lock().unwrap().push((nome.to_string(), a));
        RisultatoStrumento { contenuto: "ok".into(), errore: false, riassunto: format!("fatto {nome}") }
    }
}

/// Spins up a small HTTP server answering MCP requests via [`rispondi_http`] with the given
/// registry, on a free port, and returns its base URL.
async fn server_mcp(reg: Arc<RegistroMcp>) -> String {
    let app = Router::new().route(
        "/mcp",
        post(move |h: HeaderMap, body: Bytes| {
            let reg = Arc::clone(&reg);
            async move {
                let g = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).map(str::to_string);
                let (s, v) = rispondi_http(
                    &reg,
                    g("host").as_deref(),
                    g("origin").as_deref(),
                    g("authorization").as_deref(),
                    &body,
                )
                .await;
                (StatusCode::from_u16(s).unwrap(), v.map(|v| v.to_string()).unwrap_or_default())
            }
        }),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    url
}

/// An `Agente` configuration pointing at the compiled fake agent binary
/// (`CARGO_BIN_EXE_cs-ai-agente-finto`) with the given environment variables.
fn agente(ambiente: &[(&str, String)]) -> Agente {
    Agente {
        id: "finto".into(),
        nome: "Agente finto".into(),
        comando: env!("CARGO_BIN_EXE_cs-ai-agente-finto").into(),
        argomenti: vec![],
        ambiente: ambiente.iter().map(|(k, v)| (k.to_string(), v.clone())).collect::<BTreeMap<_, _>>(),
    }
}

/// A request to the engine: a system prompt built from [`istruzioni`] with comments and
/// changes allowed, a user message with `testo`, the Scrivistorie tool definitions and a time
/// limit of `secondi` seconds.
fn richiesta(testo: &str, secondi: u64) -> Richiesta {
    let azioni = Azioni { commenti: true, modifiche: true, ..Default::default() };
    Richiesta {
        modello: None,
        provider: None,
        sistema: format!("Sei un editor.{}", istruzioni(azioni)),
        messaggi: vec![MessaggioModello { ruolo: Ruolo::Utente, testo: testo.into() }],
        strumenti: definizioni(azioni),
        limiti: Limiti { secondi, ..Limiti::default() },
    }
}

/// A `MotoreAcp` configured with the given registry, the fake agent, an optional MCP server
/// URL, the working directory and a fresh run id.
fn motore(reg: &Arc<RegistroMcp>, url: Option<String>, a: Agente, dir: &std::path::Path) -> MotoreAcp {
    MotoreAcp {
        agente: a,
        mcp: Arc::clone(reg),
        titolare: Titolare {
            utente: Uuid::nil(),
            spazio: Uuid::nil(),
            dialogo: Uuid::nil(),
            run: Uuid::now_v7(),
        },
        mcp_url: url,
        ponte: None,
        cartelle: dir.to_path_buf(),
        riprendi: None,
    }
}

/// Drains an event channel until it closes, collecting every event in order.
async fn raccogli(mut rx: mpsc::Receiver<Evento>) -> Vec<Evento> {
    let mut v = Vec::new();
    while let Some(e) = rx.recv().await {
        v.push(e);
    }
    v
}

/// The fake agent runs with Scrivistorie's tools from the MCP server, denies the Bash
/// terminal, and produces the expected tool events and rows.
#[tokio::test(flavor = "multi_thread")]
async fn agente_con_gli_strumenti_di_scrivistorie() {
    let dir = tempfile::tempdir().unwrap();
    let reg = Arc::new(RegistroMcp::default());
    let url = server_mcp(Arc::clone(&reg)).await;
    let es = Arc::new(Registra::default());
    let m = motore(&reg, Some(url), agente(&[]), dir.path());
    let (tx, rx) = mpsc::channel(256);
    let raccolti = tokio::spawn(raccogli(rx));
    let esito = m
        .invia(richiesta("Rileggi [b1] e proponi", 60), es.clone(), tx, CancellationToken::new())
        .await
        .unwrap();
    let eventi = raccolti.await.unwrap();
    assert_eq!(esito.motivo, MotivoFine::Completata);
    assert!(
        esito.testo.contains("Strumenti: commenta, proponi_modifica, proponi_campo, proponi_oggetto."),
        "{}",
        esito.testo
    );
    assert!(
        esito.testo.contains("Commento: ok.") && esito.testo.contains("Proposta: ok."),
        "{}",
        esito.testo
    );
    assert!(esito.testo.contains("Permesso: no."), "il terminale si nega: {}", esito.testo);
    let chiamate = es.0.lock().unwrap().clone();
    assert_eq!(chiamate.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["commenta", "proponi_modifica"]);
    assert!(eventi.iter().any(|e| matches!(e, Evento::Pensiero { .. })));
    // Le righe: gli strumenti di Scrivistorie dal server MCP, il permesso negato, e niente
    // righe doppie dall'agente per i nostri strumenti.
    let righe: Vec<String> = eventi
        .iter()
        .filter_map(|e| match e {
            Evento::Strumento { nome, stato: StatoStrumento::Riuscito { riassunto }, .. } => {
                Some(format!("ok {nome}: {riassunto}"))
            }
            Evento::Strumento { nome, stato: StatoStrumento::Fallito { errore }, .. } => {
                Some(format!("ko {nome}: {errore}"))
            }
            _ => None,
        })
        .collect();
    assert!(righe.contains(&"ok commenta: fatto commenta".to_string()), "{righe:?}");
    assert!(righe.iter().any(|r| r.starts_with("ko Bash: rm -rf /tmp/x: permesso negato")), "{righe:?}");
    assert!(!righe.iter().any(|r| r.contains("mcp__scrivistorie")), "{righe:?}");
    // La cartella dell'agente è quella del dialogo.
    assert!(dir.path().join(Uuid::nil().to_string()).join("cwd-vista.txt").exists());
}

/// A stop request is honored and the agent's child processes are closed even when
/// the agent ignores the signal.
#[tokio::test(flavor = "multi_thread")]
async fn stop_ignorato_e_figli_chiusi() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("..").join(format!("figlio-{}.pid", Uuid::now_v7()));
    let reg = Arc::new(RegistroMcp::default());
    let url = server_mcp(Arc::clone(&reg)).await;
    let m = motore(&reg, Some(url), agente(&[("FINTO_PID", pid_file.display().to_string())]), dir.path());
    let (tx, mut rx) = mpsc::channel(1024);
    let stop = CancellationToken::new();
    let s2 = stop.clone();
    let lettore = tokio::spawn(async move {
        let mut testo = String::new();
        while let Some(e) = rx.recv().await {
            if let Evento::Testo { testo: t } = e {
                testo.push_str(&t);
                if testo.contains("Permesso:") && !s2.is_cancelled() {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    s2.cancel();
                }
            }
        }
    });
    let inizio = std::time::Instant::now();
    let esito = m.invia(richiesta("lento", 60), Arc::new(Registra::default()), tx, stop).await.unwrap();
    lettore.await.unwrap();
    assert_eq!(esito.motivo, MotivoFine::Fermata);
    assert!(inizio.elapsed() < Duration::from_secs(15), "l'agente che ignora lo stop si chiude");
    assert!(esito.testo.contains("Permesso: no."));
    #[cfg(unix)]
    {
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        let _ = std::fs::remove_file(&pid_file);
        // Vivo: c'è e non è uno zombie in attesa che qualcuno lo raccolga.
        tokio::time::sleep(Duration::from_millis(200)).await;
        let stat = std::fs::read_to_string(format!("/proc/{}/stat", pid.trim())).unwrap_or_default();
        let vivo = if std::path::Path::new("/proc/self/stat").exists() {
            !stat.is_empty() && stat.rsplit(')').next().and_then(|r| r.split_whitespace().next()) != Some("Z")
        } else {
            std::process::Command::new("kill").args(["-0", pid.trim()]).status().unwrap().success()
        };
        assert!(!vivo, "il figlio lasciato vivo dall'agente si chiude con il gruppo");
    }
}

/// Time limits apply to the agent too; permission prompts and a missing command
/// surface as engine errors.
#[tokio::test(flavor = "multi_thread")]
async fn tempo_scaduto_accesso_e_comando_mancante() {
    let dir = tempfile::tempdir().unwrap();
    let reg = Arc::new(RegistroMcp::default());
    let url = server_mcp(Arc::clone(&reg)).await;
    // Il limite di tempo vale anche per l'agente.
    let m = motore(&reg, Some(url.clone()), agente(&[]), dir.path());
    let (tx, rx) = mpsc::channel(4096);
    tokio::spawn(raccogli(rx));
    let esito = m
        .invia(richiesta("lento", 1), Arc::new(Registra::default()), tx, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(esito.motivo, MotivoFine::Limite { quale: "tempo".into() });
    // L'agente chiede di accedere.
    let m = motore(&reg, Some(url.clone()), agente(&[("FINTO_ACCESSO", "1".into())]), dir.path());
    let (tx, _rx) = mpsc::channel(64);
    let e = m
        .invia(richiesta("ciao", 30), Arc::new(Registra::default()), tx, CancellationToken::new())
        .await
        .unwrap_err();
    assert!(matches!(&e, ErroreMotore::Accesso(m) if m.contains("Agente finto chiede di accedere")), "{e}");
    // Un comando che non c'è.
    let mut a = agente(&[]);
    a.comando = "scrivistorie-agente-che-non-esiste".into();
    let m = motore(&reg, Some(url), a, dir.path());
    let (tx, _rx) = mpsc::channel(64);
    let e = m
        .invia(richiesta("ciao", 30), Arc::new(Registra::default()), tx, CancellationToken::new())
        .await
        .unwrap_err();
    assert!(matches!(&e, ErroreMotore::Configurazione(m) if m.contains("non si trova")), "{e}");
}

/// A session is resumed across messages when the agent can do it; unknown sessions
/// open a new one with the history, agents that cannot resume never emit session events.
#[tokio::test(flavor = "multi_thread")]
async fn sessione_ripresa_se_l_agente_sa_farlo() {
    let dir = tempfile::tempdir().unwrap();
    let reg = Arc::new(RegistroMcp::default());
    let url = server_mcp(Arc::clone(&reg)).await;
    let storia = |ultimo: &str| {
        let mut r = richiesta(ultimo, 30);
        r.messaggi.insert(0, MessaggioModello { ruolo: Ruolo::Utente, testo: "Prima".into() });
        r.messaggi.insert(1, MessaggioModello { ruolo: Ruolo::Assistente, testo: "Risposta".into() });
        r
    };
    let manda = |riprendi: Option<String>, carica: bool| {
        let (reg, url, dir) = (Arc::clone(&reg), url.clone(), dir.path().to_path_buf());
        async move {
            let amb: Vec<(&str, String)> = if carica { vec![("FINTO_CARICA", "1".into())] } else { vec![] };
            let mut m = motore(&reg, Some(url), agente(&amb), &dir);
            m.riprendi = riprendi;
            let (tx, rx) = mpsc::channel(256);
            let raccolti = tokio::spawn(raccogli(rx));
            let e = m
                .invia(storia("Ancora"), Arc::new(Registra::default()), tx, CancellationToken::new())
                .await
                .unwrap();
            (e.testo, raccolti.await.unwrap())
        }
    };
    // Prima volta: sessione nuova, con la storia; l'agente la dichiara riprendibile.
    let (t, ev) = manda(None, true).await;
    assert!(t.starts_with("Sessione nuova, storia nel prompt: sì."), "{t}");
    assert!(ev.iter().any(|e| matches!(e, Evento::Sessione { id } if id == "s1")));
    // Poi: ripresa, senza storia nel prompt; la storia rimandata dall'agente non si mostra.
    let (t, _) = manda(Some("s1".into()), true).await;
    assert!(t.starts_with("Sessione ripresa, storia nel prompt: no."), "{t}");
    assert!(!t.contains("STORIA VECCHIA"));
    // Una sessione che l'agente non conosce: se ne apre una nuova, con la storia.
    let (t, _) = manda(Some("s9".into()), true).await;
    assert!(t.starts_with("Sessione nuova, storia nel prompt: sì."), "{t}");
    // Un agente che non sa riprendere: niente evento, sempre la storia.
    let (t, ev) = manda(Some("s1".into()), false).await;
    assert!(t.starts_with("Sessione nuova, storia nel prompt: sì."), "{t}");
    assert!(!ev.iter().any(|e| matches!(e, Evento::Sessione { .. })));
}
