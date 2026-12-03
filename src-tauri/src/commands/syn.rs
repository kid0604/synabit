use crate::db::Hold;
use crate::error::AppError;
use tauri::Emitter;
use crate::models::syn::{
    ModelInfo, ProviderStatus, RagConfig, SynChatRequest, SynConversation, SynConversationFull,
    SynMessage, SynProvider, SynSettings,
};
use crate::syn::engine::DriveRequest;
use crate::syn::prompt::{ChatPrompt, PromptPlan, PromptPreview, DEFAULT_BUDGET_CHARS};
use crate::syn::provider::{ollama::OllamaProvider, ChatProvider};
use crate::syn::registry::Registry;
use crate::syn::run::{Budget, Run, RunSummary};
use crate::syn::{conversation, engine::SynEngine, rag};

/// Build the provider the vault's settings ask for.
///
/// The API key is fetched here, from the keychain, rather than read out of
/// `settings` — it is never in `settings`, on purpose. See the doc comment on
/// `SynSettings`.
/// How long a keychain read may take before the app gives up on it.
///
/// The keychain is not a file read. macOS decides whether the *binary asking*
/// is allowed near the item, and when it is not sure it puts a dialog in front
/// of a person and blocks the caller until they answer — with no timeout, on
/// whatever thread asked.
///
/// A development build hits this constantly: `tauri dev` recompiles on every
/// Rust change, and a recompiled binary is a different binary, so the "always
/// allow" granted to the last one does not cover it. Every rebuild earns a new
/// prompt.
///
/// The cost was the whole app. `syn_check_status` reads the key before it
/// touches the network, so a pending dialog left that command open forever —
/// visible in a Web Inspector Network panel as a `syn_check_status` with no
/// size and no time, still spinning. The Rust process sat idle, the timeline
/// was empty, and it read as a freeze.
///
/// Eight seconds: long enough that somebody who sees the dialog and clicks it
/// is served, short enough that somebody who does not is not held hostage.
const KEYCHAIN_PATIENCE: std::time::Duration = std::time::Duration::from_secs(8);

/// The API key, or `None` if the keychain will not answer promptly.
///
/// `spawn_blocking` because the read blocks a thread, and the timeout because
/// a blocked thread must not become a blocked command. Answering `None` is the
/// honest outcome: without a key the provider reports "not connected", which
/// is a screen the user can act on, rather than a spinner that never resolves.
pub(crate) async fn api_key_for<R: tauri::Runtime>(app: &tauri::AppHandle<R>, slot: &'static str) -> Option<String> {
    let handle = app.clone();
    let read = tokio::task::spawn_blocking(move || {
        crate::secrets::SecretManager::get_syn_api_key(crate::secrets::concrete(&handle), slot)
    });

    match tokio::time::timeout(KEYCHAIN_PATIENCE, read).await {
        Ok(Ok(key)) => key,
        Ok(Err(e)) => {
            log::warn!("[Syn] Keychain read panicked: {e}");
            None
        }
        Err(_) => {
            log::warn!(
                "[Syn] The keychain did not answer within {}s — most likely a macOS \
                 permission dialog is waiting. Carrying on without the key; approve it and \
                 the next check will pick it up.",
                KEYCHAIN_PATIENCE.as_secs()
            );
            None
        }
    }
}

pub(crate) async fn provider_for<R: tauri::Runtime>(app: &tauri::AppHandle<R>, settings: &SynSettings) -> Box<dyn ChatProvider> {
    // The eval harness answers with the model it is measuring, keyed from its
    // own environment rather than this machine's keychain. See `syn::eval`.
    #[cfg(any(test, feature = "eval"))]
    if let Some(provider) = crate::syn::eval::provider_override(settings) {
        return provider;
    }
    // Ollama has no key, and the keychain is not asked for one: a read can wait
    // on a macOS permission dialog, and nothing should wait on that for a
    // provider that would ignore the answer.
    let key = if settings.provider.is_local() {
        None
    } else {
        api_key_for(app, settings.provider.key_slot()).await
    };
    crate::syn::provider::for_settings(settings, key)
}

/// The user's standing instructions, from the file if there is one.
///
/// `{vault}/SYN.md` wins whenever it exists; `custom_system_prompt` is what a
/// vault written before the file existed still carries, and is moved into the
/// file the first time this runs. Two sources for one thing is how they drift,
/// so this is the only place either is read. See `syn::instructions`.
fn standing_instructions<R: tauri::Runtime>(app: &tauri::AppHandle<R>, vault_path: &str, settings: &SynSettings) -> Option<String> {
    if let Some(from_settings) = settings.custom_system_prompt.as_deref() {
        crate::syn::instructions::migrate(vault_path, from_settings);
    }
    // The retired `personality` setting, carried across once. A voice somebody
    // chose must not disappear in an upgrade with nothing saying why — the same
    // reason `custom_system_prompt` was moved rather than dropped.
    if let Some(chosen) = settings.personality.as_deref() {
        crate::syn::instructions::migrate_personality(vault_path, chosen);
    }
    let own = crate::syn::instructions::load(vault_path)
        .or_else(|| settings.custom_system_prompt.clone())
        .as_deref()
        .and_then(crate::syn::instructions::block);
    // Family-safe answers go on after the user's own text, never inside it:
    // this is the one place every chat prompt's standing instructions come
    // from — the app, Telegram, routines, a skill trial and the prompt preview
    // all pass through here — and appending here is what keeps an edit to
    // `SYN.md` from quietly dropping it. See `syn::family_safe`.
    //
    // Whether it is on is this device's to say, not the vault file's:
    // `settings.family_safe` only ever carries an old "on" across, once.
    let on = crate::syn::family_safe::is_on(Some(app), settings.family_safe);
    crate::syn::family_safe::append(own, on)
}

pub(crate) fn settings_for(vault_path: &str) -> SynSettings {
    crate::syn::settings::load_settings(vault_path).unwrap_or_default()
}

/// "Syn kể lại" for one person: a few sentences, each resting on a record.
///
/// Every sentence the model writes without a record behind it is removed
/// before this returns; see `syn::narrative`. A note locked with the app PIN
/// is not put in front of the model (`docs/features/timeline.md` §13.3).
#[tauri::command]
pub async fn syn_narrate_person(
    app: tauri::AppHandle,
    vault_path: String,
    person_id: String,
    locale: Option<String>,
    state: tauri::State<'_, crate::db::DbState>,
    timeline: tauri::State<'_, crate::timeline::TimelineState>,
) -> Result<crate::syn::narrative::Narrative, AppError> {
    use crate::syn::narrative::{self, Narrative};

    let settings = settings_for(&vault_path);
    if !settings.enabled {
        return Err(AppError::General(SWITCHED_OFF.to_string()));
    }
    let model = settings
        .default_model
        .clone()
        .ok_or_else(|| AppError::General("No model is configured".to_string()))?;
    let today = chrono::Local::now().date_naive();

    // The timeline's lock first, then the cache's, as everywhere else.
    let (name, sources) = {
        let mut store = timeline.lock().unwrap_or_else(|e| e.into_inner());
        crate::timeline::store::catch_up_in(state.inner(), &mut store, Some(&vault_path))?;
        let db = state.lock().unwrap_or_else(|e| e.into_inner());
        let person = db
            .get_node(&person_id)?
            .ok_or_else(|| AppError::General(format!("No person at {person_id}")))?;
        let identity = person.stable_id().to_string();
        let mut names = vec![person_id.as_str()];
        if identity != person_id {
            names.push(identity.as_str());
        }
        let items: Vec<_> = store
            .about(&names, today)?
            .into_iter()
            .collect();
        let interactions: Vec<_> = db
            .nodes_about_person(&person_id, "interaction")?
            .into_iter()
            .collect();
        let named = crate::timeline::store::names_in(&db, &items);
        (person.title.clone(), narrative::sources_for(&items, &interactions, &named))
    };

    if sources.is_empty() {
        return Ok(Narrative::default());
    }

    let language = if locale.as_deref().unwrap_or("en").starts_with("vi") { "Vietnamese" } else { "English" };
    let provider = provider_for(&app, &settings).await;
    // This prompt does not go through `standing_instructions`, so family-safe
    // answers are put on here: the account is shown to whoever opens the
    // person's page. The records are the household's own, but the wording is
    // the model's. See `syn::family_safe`.
    let family_safe = crate::syn::family_safe::is_on(Some(&app), settings.family_safe);
    let messages: Vec<_> = crate::syn::family_safe::system_message(family_safe)
        .into_iter()
        .chain([crate::syn::provider::ChatMessage::new(
            "user",
            narrative::prompt(&name, &sources, language),
        )])
        .collect();
    let reply = provider
        .chat(crate::syn::provider::ChatRequest {
            model: &model,
            messages: &messages,
            temperature: Some(0.2),
            num_ctx: settings.num_ctx,
            tools: None,
            json_schema: None,
        })
        .await
        .map_err(|e| AppError::General(format!("Syn could not tell it: {e}")))?;

    let (sentences, dropped) = narrative::cited_sentences(&reply.content, sources.len());
    Ok(Narrative { sentences, sources, dropped, withheld: false })
}

/// Syn on a whiteboard: one thing done to what is selected — see
/// `syn::board_assist`. Returns the answer as JSON the board places itself.
///
/// `image` is a picture of the selection (base64 PNG), sent only for a
/// sketch, and only to a model that can see. `request` is what a diagram
/// should show and `source` a note to draw it from, for `generate`.
// A command's arguments are what the webview sends, named.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn syn_board_assist(
    app: tauri::AppHandle,
    vault_path: String,
    action: String,
    items: Vec<crate::syn::board_assist::AssistItem>,
    image: Option<String>,
    locale: Option<String>,
    request: Option<String>,
    source: Option<String>,
) -> Result<serde_json::Value, AppError> {
    use crate::syn::board_assist::{self, Action};
    use crate::syn::provider::{ChatMessage, ChatRequest};

    let action = Action::parse(&action).ok_or_else(|| AppError::General(format!("Unknown board action: {action}")))?;
    let settings = settings_for(&vault_path);
    if !settings.enabled {
        return Err(AppError::General(SWITCHED_OFF.to_string()));
    }
    let model = settings
        .default_model
        .clone()
        .ok_or_else(|| AppError::General("[syn:no_model] No model is configured".to_string()))?;
    if action == Action::Sketch {
        if image.is_none() {
            return Err(AppError::General("[syn:no_sketch] There is no sketch to read.".into()));
        }
        if !crate::syn::provider::capability::for_settings(&settings, None).vision {
            return Err(AppError::General("[syn:needs_vision] Reading a sketch needs a model that can see pictures.".into()));
        }
    } else if action == Action::Generate {
        if request.as_deref().map(str::trim).unwrap_or("").is_empty() {
            return Err(AppError::General("[syn:no_request] Say what the diagram should show.".into()));
        }
    } else if items.is_empty() {
        return Err(AppError::General("[syn:nothing_selected] Nothing is selected.".into()));
    }

    let language = if locale.as_deref().unwrap_or("en").starts_with("vi") { "Vietnamese" } else { "English" };
    let (text, schema) = board_assist::prompt(action, &items, language, request.as_deref(), source.as_deref());
    let mut ask = ChatMessage::new("user", text);
    if action == Action::Sketch {
        ask.images = image.map(|i| vec![i]);
    }
    let family_safe = crate::syn::family_safe::is_on(Some(&app), settings.family_safe);
    let messages: Vec<_> = crate::syn::family_safe::system_message(family_safe).into_iter().chain([ask]).collect();
    let provider = provider_for(&app, &settings).await;

    let request = |json_schema| ChatRequest {
        model: &model,
        messages: &messages,
        temperature: Some(0.3),
        num_ctx: settings.num_ctx,
        tools: None,
        json_schema,
    };
    // Structured output first; a server that refuses it gets the plain request,
    // and the JSON is found in the text instead.
    // Only a refusal of the schema is worth asking again without it. A
    // timeout asked again was a second five-minute wait, the first error
    // thrown away, and the board's Syn buttons busy all the while.
    let reply = match provider.chat(request(Some(&schema))).await {
        Ok(reply) => reply,
        Err(e) if schema_refused(&e.to_string()) => provider
            .chat(request(None))
            .await
            .map_err(|e| AppError::General(format!("[syn:failed] Syn could not do that: {e}")))?,
        Err(e) => return Err(AppError::General(format!("[syn:failed] Syn could not do that: {e}"))),
    };
    let answer = board_assist::json_in(&reply.content)
        .ok_or_else(|| AppError::General("[syn:unusable] Syn's answer was not something the board can use.".into()))?;
    board_assist::tidy(action, answer, &items).map_err(AppError::General)
}

/// Whether a provider's error is it turning down structured output — the one
/// failure a plain request can get past.
fn schema_refused(error: &str) -> bool {
    let e = error.to_lowercase();
    !e.contains("timed out") && !e.contains("timeout")
        && ["schema", "response_format", "format", "json", "unsupported", "not supported", "400", "422"].iter().any(|w| e.contains(w))
}

/// What every Syn command says when the switch is off.
///
/// One string, in one place, because the frontend matches on it to tell "Syn is
/// off" apart from "the model provider is unreachable" — two states that look
/// identical from the outside and mean opposite things about whether anything
/// is wrong. A message that drifted between two call sites would show the
/// user an error for a choice they made on purpose.
pub const SWITCHED_OFF: &str = "Syn is switched off";

// ═══════════════════════════════════════════════════════════════
//  PROVIDER STATUS & MODEL MANAGEMENT
// ═══════════════════════════════════════════════════════════════

/// Check whether the configured provider is reachable.
#[tauri::command]
pub async fn syn_check_status(
    app: tauri::AppHandle,
    vault_path: String,
) -> Result<ProviderStatus, AppError> {
    let settings = settings_for(&vault_path);
    provider_for(&app, &settings).await.check_status().await
}

/// List the models the configured provider will accept.
#[tauri::command]
pub async fn syn_list_models(
    app: tauri::AppHandle,
    vault_path: String,
) -> Result<Vec<ModelInfo>, AppError> {
    let settings = settings_for(&vault_path);
    provider_for(&app, &settings).await.list_models().await
}

/// What a model can do and whether it runs here — the configured one, or
/// `model` if the screen is asking about another. Sends nothing anywhere; see
/// `syn::provider::capability`.
#[tauri::command]
pub async fn syn_model_capability(
    vault_path: String,
    model: Option<String>,
) -> Result<crate::syn::provider::capability::Capability, AppError> {
    let settings = settings_for(&vault_path);
    Ok(crate::syn::provider::capability::for_settings(&settings, model.as_deref()))
}

/// Pull (download) a model from Ollama's registry.
/// Emits `syn-pull-progress` events during download.
///
/// Ollama by name, not through the provider: hosting weights is something
/// Ollama does and an OpenAI-compatible endpoint does not, so this command
/// talks to Ollama whatever the vault's chat provider happens to be. The UI
/// hides it when `ProviderStatus::supports_model_management` is false.
#[tauri::command]
pub async fn syn_pull_model(
    app: tauri::AppHandle,
    vault_path: String,
    model_name: String,
) -> Result<(), AppError> {
    let settings = settings_for(&vault_path);
    OllamaProvider::new(&settings.ollama_url)
        .pull_model(&app, &model_name)
        .await
}

/// Delete a locally stored model from Ollama.
#[tauri::command]
pub async fn syn_delete_model(vault_path: String, model_name: String) -> Result<(), AppError> {
    let settings = settings_for(&vault_path);
    OllamaProvider::new(&settings.ollama_url)
        .delete_model(&model_name)
        .await
}

// ═══════════════════════════════════════════════════════════════
//  SETTINGS & CONFIGURATION
// ═══════════════════════════════════════════════════════════════

/// Store the API key for a provider, or clear it when `key` is blank.
///
/// The key goes to the OS keychain and never to the vault. There is
/// deliberately no command that reads one back: the frontend needs to know
/// *whether* a key is set, never what it is.
#[tauri::command]
pub async fn syn_set_api_key(
    app: tauri::AppHandle,
    provider: SynProvider,
    key: String,
) -> Result<(), AppError> {
    crate::secrets::SecretManager::set_syn_api_key(Some(&app), provider.key_slot(), &key)
        .map_err(AppError::General)
}

/// Connect Syn to a model with nothing but a key: which provider is in the
/// key, the model is the best it reaches, and both are saved at once. Errors
/// are codes the card says in the person's language: `unrecognised_key`,
/// `key_rejected: …`, `no_model`. See `syn::onboarding`.
#[tauri::command]
pub async fn syn_connect_with_key(
    app: tauri::AppHandle,
    vault_path: String,
    key: String,
) -> Result<crate::syn::onboarding::Connected, AppError> {
    let key = key.trim().to_string();
    let Some((provider, base_url)) = crate::syn::onboarding::provider_for_key(&key) else {
        return Err(AppError::General("unrecognised_key".into()));
    };
    let mut settings = crate::syn::settings::load_settings(&vault_path).unwrap_or_default();
    settings.provider = provider;
    if let Some(base) = base_url {
        settings.openai_base_url = base.to_string();
    }
    // Tried with the key as typed, before it goes anywhere. Stored first and
    // taken back on failure, a mistyped key replaced one that worked — the
    // keychain has no "put back what was there" — and Syn went quiet until a
    // working key was found and typed again.
    let listed = crate::syn::provider::for_settings(&settings, Some(key.clone())).list_models().await;
    let models = listed.map_err(|e| AppError::General(format!("key_rejected: {e}")))?;
    let Some(model) = crate::syn::onboarding::best_model(&models) else {
        return Err(AppError::General("no_model".into()));
    };
    crate::secrets::SecretManager::set_syn_api_key(Some(&app), provider.key_slot(), &key).map_err(AppError::General)?;
    settings.default_model = Some(model.clone());
    settings.default_models.insert(provider, model.clone());
    settings.enabled = true;
    let settings = keep_family_safe_as_filed(&vault_path, settings);
    crate::syn::settings::save_settings(&vault_path, &settings)?;
    Ok(crate::syn::onboarding::Connected { provider, model })
}

/// Something typed while Syn works in a conversation, for that work: true when
/// a run took it at its next round, false when none is working (send it as an
/// ordinary message). See `engine::steer`.
#[tauri::command]
pub async fn syn_steer(conversation_id: String, text: String) -> Result<bool, AppError> {
    Ok(crate::syn::engine::steer(&conversation_id, &text))
}

/// The work in a conversation that stopped short and can be carried on. See
/// `run::continuable`.
#[tauri::command]
pub async fn syn_continuable(vault_path: String, conversation_id: String) -> Result<Option<serde_json::Value>, AppError> {
    Ok(crate::syn::run::continuable(&vault_path, &conversation_id))
}

/// Whether a key is stored for a provider.
#[tauri::command]
pub async fn syn_has_api_key(
    app: tauri::AppHandle,
    provider: SynProvider,
) -> Result<bool, AppError> {
    Ok(crate::secrets::SecretManager::has_syn_api_key(
        Some(&app),
        provider.key_slot(),
    ))
}

/// Get current Syn settings for the vault.
///
/// `family_safe` is this device's, not the file's: see `syn::family_safe`.
#[tauri::command]
pub async fn syn_get_settings(app: tauri::AppHandle, vault_path: String) -> Result<SynSettings, AppError> {
    let mut settings = crate::syn::settings::load_settings(&vault_path)?;
    settings.family_safe = crate::syn::family_safe::is_on(Some(&app), settings.family_safe);
    Ok(settings)
}

/// Save Syn settings for the vault.
///
/// Never changes family-safe answers, either way. The file keeps whatever it
/// already said — only an old "on" is ever read from it — and switching them
/// goes through `commands::app_lock::set_family_safe`, which asks for the PIN.
/// Before this, saving `family_safe: false` here was the way round the PIN.
#[tauri::command]
pub async fn syn_save_settings(vault_path: String, settings: SynSettings) -> Result<(), AppError> {
    let settings = keep_family_safe_as_filed(&vault_path, settings);
    crate::syn::settings::save_settings(&vault_path, &settings)
}

fn keep_family_safe_as_filed(vault_path: &str, mut settings: SynSettings) -> SynSettings {
    settings.family_safe = crate::syn::settings::load_settings(vault_path)
        .map(|on_disk| on_disk.family_safe)
        .unwrap_or(false);
    settings
}

// ═══════════════════════════════════════════════════════════════
//  CHAT / STREAMING (with RAG + Settings)
// ═══════════════════════════════════════════════════════════════

/// Send a message from the app, and stream the answer back into it.
///
/// The app's door onto `send_message_inner`, and nothing more. The work lives
/// in the function so that every surface goes through the same code — the
/// switch, the prompt, the ceilings, the reflection — rather than a copy for
/// each that drifts from the others. See `syn::surface`.
#[tauri::command]
pub async fn syn_send_message(
    app: tauri::AppHandle,
    vault_path: String,
    request: SynChatRequest,
) -> Result<SynMessage, AppError> {
    send_message_inner(&app, &vault_path, request, crate::syn::surface::Surface::App).await
}

/// Answer one message, from wherever it was sent.
///
/// Flow:
/// 1. Load settings from vault
/// 2. Load the conversation from disk
/// 3. Add the user message to the conversation
/// 4. Run RAG retrieval pipeline to gather vault context (if enabled)
/// 5. Build system prompt with personality + vault context + custom prompt
/// 6. Call Ollama with streaming (emits `syn-stream-token` events)
/// 7. Attach RAG sources to the assistant response
/// 8. Save the conversation back to disk
/// 9. Auto-generate a title if this is the first user message
/// 10. Return the assistant's complete SynMessage
///
/// The database and the browsing slot are taken from the app handle rather
/// than passed in, because a caller that is not a command — a bot polling in
/// the background — has no `State` to pass.
pub async fn send_message_inner<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    vault_path: &str,
    request: SynChatRequest,
    surface: crate::syn::surface::Surface,
) -> Result<SynMessage, AppError> {
    use tauri::Manager;
    let state = app.state::<crate::db::DbState>();
    let browser_state = app.state::<crate::syn::browser::Waiting>();

    // 1. Load settings (graceful fallback to defaults)
    let settings = crate::syn::settings::load_settings(vault_path).unwrap_or_default();

    // Off means off, and it has to be enforced here rather than only on the
    // screen. A switch that hides the composer while the command still answers
    // is a switch that lies: the ask bar, a stale window and anything added
    // later all reach this function, and only this function can refuse them.
    //
    // Nothing is written before this returns — no conversation is touched, no
    // run file appears — so switching Syn off mid-thought leaves nothing behind.
    if !settings.enabled {
        return Err(AppError::General(SWITCHED_OFF.to_string()));
    }

    // 2. The conversation, and which model answers in it.
    //
    // Under the conversation's lock, and only for the read: the run below may
    // take minutes, and another message on this conversation — a phone sending
    // "thanks" while a long question is still being worked on — must not wait
    // for it. Step 10 reads the file again and puts this turn in beside
    // whatever arrived meanwhile. See `conversation::hold`.
    let held = conversation::hold(&request.conversation_id).await;
    let mut conv = conversation::get_conversation(vault_path, &request.conversation_id)?;
    drop(held);
    let model = choose_model(&request, &conv, &settings, surface);

    // A question is answered once. Taken before anything is written, so a
    // second press — or a second device — is refused with nothing left behind.
    // See `run::claim_resume`.
    let stopped = match request.resume_run.as_deref() {
        Some(id) => Some(crate::syn::run::claim_resume(vault_path, id)?),
        None => None,
    };

    // 3. The question, as it goes into the conversation.
    let turn = open_turn(&mut conv, &request)?;
    let question = turn.question.clone();

    // 4. Everything the prompt is built from.
    let gathered = gather(app, state.inner(), vault_path, &settings, &request, &question, &conv.messages)?;

    // 5–6. The prompt, and the history it goes out with.
    let (messages_for_llm, carried) = messages_for(app, vault_path, &settings, &request, surface, &gathered, &conv.messages);

    // 7–8. What this run may reach, and the run itself.
    let (mut run, resume_call) = start_run(app, vault_path, &settings, &request, surface, &question, gathered.counted.is_some(), carried, stopped);
    // Retrieval put somebody else's words in the prompt: a feed article's
    // summary, or text out of a file. That is the same reading as the tools
    // that fetch them, and the run is treated the same way. See `syn::taint`.
    if gathered.read_untrusted {
        run.read_untrusted = true;
    }
    // Every tool, even when the count is already in the prompt. A count that
    // answers is said in the first round anyway; one that does not is a
    // question the model has to go and look at, and taking the tools away
    // left it saying "ask me again" (2026-11-06). See `syn::tempo`.
    let registry = Registry::for_chat();
    // Use settings temperature as default, allow per-request override
    let temperature = request.temperature.or(Some(settings.temperature));

    let engine = SynEngine::new(provider_for(app, &settings).await);
    let assistant_message_id = uuid::Uuid::new_v4().to_string();

    let driven = engine
        .drive(
            &mut run,
            DriveRequest {
                app,
                message_id: &assistant_message_id,
                history: &messages_for_llm,
                model: &model,
                temperature,
                registry: &registry,
                db: state.inner(),
                vault_path,
                num_ctx: settings.num_ctx,
                max_history: settings.max_history_messages,
                browser: &browser_state,
                resume_call,
            },
        )
        .await;
    let mut assistant_message = match driven {
        Ok(message) => message,
        Err(e) => {
            // Failed before doing anything — the provider down, say — so the
            // question is still open and answering it again should work.
            if let Some(id) = run.resumed_from.as_deref() {
                if run.spent.tool_calls == 0 {
                    crate::syn::run::release_resume(vault_path, id);
                }
            }
            return Err(e);
        }
    };

    // 9. What the answer stands on.
    settle(&mut run, &mut assistant_message, gathered.retrieval, &request.conversation_id);
    if !assistant_message.content.trim().is_empty() {
        // Written down, or it was never decided. `drive` saved the run for the
        // last time before `settle` existed, so the footing was computed, put
        // on a struct that nothing saved again, and dropped — every run on disk
        // read `null`, and `footing::tally` counted the vault's whole history
        // as unmeasured.
        crate::syn::run::save_run_best_effort(vault_path, &run);
    }

    // An answer that says it did something, with nothing behind it: three
    // from Telegram on 2026-10-12 and -14 said "Đã lưu" and "Đã ghi" and
    // called no tool, and nothing was kept. See `invariants`.
    let went_through = assistant_message
        .tool_calls_log
        .iter()
        .flatten()
        .any(|call| crate::syn::engine::tool_succeeded(&call.result_preview));
    if !went_through && crate::invariants::claims_action(&assistant_message.content) {
        crate::invariants::report(
            "syn.claims-match-tools",
            Some(&run.id),
            serde_json::json!({ "surface": format!("{surface:?}").to_lowercase(), "model": model, "tool_calls": run.spent.tool_calls }),
        );
    }

    // 10. Into the conversation file.
    let conv = write_turn(vault_path, &request, surface, conv, turn, &assistant_message, &model, &settings, &run.steered).await?;

    // 11. Look back at the exchange, in the background.
    reflect_after(app, state.inner(), vault_path, &settings, &model, &question, &assistant_message, &conv, &run, &request.conversation_id).await;

    // 12. Keep the person's task list true to what they just said, in the
    // background too. See `syn::upkeep`.
    keep_up_after(app, state.inner(), vault_path, &settings, &model, &question, &assistant_message, &conv, &run, &request.conversation_id, surface).await;

    Ok(assistant_message)
}

/// Which model answers: what this send asked for, then what the conversation
/// has been using, then the vault default.
///
/// The conversation's pin is only honoured while it still means something.
/// A model name is only valid for the provider it came from — `gemma4:e4b`
/// is a real model on Ollama and a 404 on OpenAI — so a conversation
/// started under a different provider has its pin ignored rather than sent
/// to an endpoint that has never heard of it. A conversation written before
/// providers existed records none, and those were all Ollama.
///
/// Telegram does not keep a pin at all: it answers with the default. Every
/// turn writes what answered back as the pin, and nothing on the phone ever
/// chooses a model, so the pin was only ever the default of the day the chat
/// began. The Telegram conversation of 2026-09-13 was still answered by
/// `gpt-5.6-luna` a month later, with the vault's default long since
/// `gpt-6-luna` — and it was there, not in the app, that the Pi went
/// unreached. Changing the default in settings has to reach the phone.
fn choose_model(request: &SynChatRequest, conv: &SynConversationFull, settings: &SynSettings, surface: crate::syn::surface::Surface) -> String {
    let pinned_provider = conv.meta.provider.unwrap_or(SynProvider::Ollama);
    let conversation_model = if surface == crate::syn::surface::Surface::Telegram {
        None
    } else if pinned_provider == settings.provider {
        conv.meta.model.clone()
    } else {
        if let Some(stale) = &conv.meta.model {
            log::info!(
                "[Syn] Ignoring `{}`, pinned to this conversation under {:?}, now that the provider is {:?}",
                stale,
                pinned_provider,
                settings.provider
            );
        }
        None
    };

    request
        .model
        .clone()
        .or(conversation_model)
        .or_else(|| settings.default_model.clone())
        .unwrap_or_else(|| "llama3.2".to_string())
}

/// The question this send asks, and what it changes in the conversation.
struct Turn {
    /// The words the run is about.
    question: String,
    /// The user message to write, when it is a new one.
    asked: Option<SynMessage>,
    /// The empty turn a stopped run left, which this answer will replace.
    placeholder: Option<String>,
}

/// Open the turn: append the question — unless this is the same question
/// being carried on after Syn stopped to ask permission.
///
/// Carrying on is not a new turn. Nobody typed anything: they pressed a
/// button on a card, and the question still on the table is the one they
/// already asked. Appending "" as a user message would put an empty bubble
/// in the conversation and hand the model a turn with nothing in it. See
/// `syn_answer_consent`.
fn open_turn(conv: &mut SynConversationFull, request: &SynChatRequest) -> Result<Turn, AppError> {
    // Carrying on *with words* — the answer to "which one" — is a new turn
    // that carries the stopped run's work with it. The words are the person's
    // and go in the conversation; the empty bubble the stop left goes, as it
    // does below.
    if request.resume_run.is_some() && !request.message.trim().is_empty() {
        let placeholder = if conv
            .messages
            .last()
            .is_some_and(|m| m.role == "assistant" && m.content.trim().is_empty())
        {
            conv.messages.pop().map(|m| m.id)
        } else {
            None
        };
        let user_message = SynMessage {
            id: uuid::Uuid::new_v4().to_string(),
            role: "user".to_string(),
            content: request.message.clone(),
            model: None,
            timestamp: chrono::Utc::now().to_rfc3339(),
            tokens: None,
            duration_ms: None,
            sources: None,
            footing: None,
            tool_calls_log: None,
            images: request.images.clone(),
            plan: None,
        };
        conv.messages.push(user_message.clone());
        return Ok(Turn { question: request.message.clone(), asked: Some(user_message), placeholder });
    }

    if request.resume_run.is_some() {
        // The stopped run left an assistant turn with no words in it — that is
        // what `LoopEnd::NeedsConsent` assembles. Dropped rather than kept:
        // sending it back to the model is a turn that says nothing, and some
        // providers refuse an empty assistant message outright.
        let mut placeholder = None;
        if conv
            .messages
            .last()
            .is_some_and(|m| m.role == "assistant" && m.content.trim().is_empty())
        {
            placeholder = conv.messages.pop().map(|m| m.id);
        }

        let Some(asked) = conv.messages.iter().rev().find(|m| m.role == "user") else {
            return Err(AppError::General(
                "There is nothing to carry on with in this conversation".to_string(),
            ));
        };
        return Ok(Turn { question: asked.content.clone(), asked: None, placeholder });
    }

    // Asked again: the old pair goes, so it is neither shown twice nor sent
    // back as the thing to improve on. An id that is not an answer in this
    // conversation is ignored rather than refused — the question still
    // deserves one. See `SynChatRequest::replacing`.
    if let Some(answer) = request.replacing.as_deref() {
        if let Some(at) = conv.messages.iter().position(|m| m.id == answer && m.role == "assistant") {
            let from = conv.messages[..at].iter().rposition(|m| m.role == "user").unwrap_or(at);
            conv.messages.truncate(from);
        }
    }

    let user_message = SynMessage {
        id: uuid::Uuid::new_v4().to_string(),
        role: "user".to_string(),
        content: request.message.clone(),
        model: None,
        timestamp: chrono::Utc::now().to_rfc3339(),
        tokens: None,
        duration_ms: None,
        sources: None,
        footing: None,
        tool_calls_log: None,
        images: request.images.clone(),
        plan: None,
    };
    conv.messages.push(user_message.clone());
    Ok(Turn { question: request.message.clone(), asked: Some(user_message), placeholder: None })
}

/// Everything the prompt is built from, read in one go.
struct Gathered {
    retrieval: crate::models::syn::RetrievalResult,
    context: String,
    remembered: Option<String>,
    skill_index: Option<String>,
    /// The steps of the one skill matched to this question, already rendered
    /// by `skill::chosen_block`. Which skill it was is read back off the prompt
    /// as sent, into `stats::Carried::skill_injected`.
    chosen_skill: Option<String>,
    thread_block: Option<String>,
    /// The count, when the index already answers the question. Its presence
    /// is what makes this an instant turn. See `syn::tempo`.
    counted: Option<String>,
    timeline_block: Option<String>,
    /// How many memories the store held, every one handed to `memory_block`.
    /// What the prompt does not show of them was left out. See `stats::Carried`.
    memories: usize,
    /// How long retrieval took, or `None` when it is switched off.
    retrieval_ms: Option<u64>,
    /// Whether retrieval put somebody else's words in the prompt.
    read_untrusted: bool,
}

/// Whether retrieval put somebody else's words in the prompt.
///
/// A file counts when the index holds words read out of it — its text, or a
/// caption or transcript made of it — and when that cannot be told. A photo
/// with none is a name and an extension. See `taint::untrusted_source`.
fn retrieved_untrusted(db: &crate::db::DbBridge, chunks: &[crate::models::syn::ContextChunk]) -> bool {
    chunks.iter().any(|chunk| {
        // A note a connector's mirror wrote is that connector's words.
        crate::syn::connector::mirror::connector_of_path(&chunk.source_id).is_some()
            || crate::syn::taint::untrusted_source(&chunk.source_type, || {
            db.file_text_joined(&chunk.source_id).map_or(true, |text| !text.trim().is_empty())
        })
            // A clipped page, which is a note by every other measure.
            || (!matches!(chunk.source_type.as_str(), "file" | "feed_article" | "finance")
                && db
                    .get_node(&chunk.source_id)
                    .ok()
                    .flatten()
                    .is_some_and(|n| crate::syn::taint::from_outside(&n.properties)))
    })
}

/// Step 4: retrieval, memory, skills, the thread, the count and the timeline.
fn gather<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    state: &crate::db::DbState,
    vault_path: &str,
    settings: &SynSettings,
    request: &SynChatRequest,
    question: &str,
    history: &[SynMessage],
) -> Result<Gathered, AppError> {
    let config = if settings.rag_enabled {
        RagConfig {
            enabled: true,
            max_context_chars: settings.max_context_chars,
            include_finance: settings.include_finance,
            include_feeds: settings.include_feeds,
            graph_expansion_depth: settings.graph_expansion_depth,
        }
    } else {
        RagConfig {
            enabled: false,
            ..RagConfig::default()
        }
    };

    // A question that names a time is answered from the timeline, looked up
    // here, before the model is asked, rather than left for the model to think
    // of a tool: `recall` went uncalled in fifteen runs of fifteen. Read before
    // the vault cache is locked below, because the timeline's lock is always
    // taken first. See `timeline::asked`.
    let asked_about = crate::timeline::asked::span_in(question, chrono::Local::now().date_naive());
    let events: Option<Vec<crate::timeline::store::Event>> = asked_about.as_ref().and_then(|asked| {
        use tauri::Manager;
        let timeline = app.state::<crate::timeline::TimelineState>();
        let mut store = timeline.lock().unwrap_or_else(|e| e.into_inner());
        crate::timeline::store::catch_up_in(state, &mut store, Some(vault_path))
            .and_then(|_| store.query(asked.span, chrono::Local::now().date_naive()))
            .map_err(|e| log::warn!("[Syn] Could not read the timeline: {e}"))
            .ok()
    });

    // Retrieval, memory and the skill index in one lock: they are all reads,
    // and the lock has to be gone before anything async.
    let db = state
        .hold();

    // What the timeline holds for the time asked about.
    let timeline_block = asked_about.as_ref().zip(events.as_ref()).map(|(asked, items)| {
        let shown: Vec<_> = items.to_vec();
        let named = crate::timeline::store::names_in(&db, &shown);
        crate::timeline::asked::block(asked, &shown, &named)
    });

    // What Syn remembers is not conditional on `rag_enabled`. That setting
    // is about searching the vault for this question; a pinned memory is
    // what Syn knows about the person, and turning off retrieval should not
    // give them an assistant that has forgotten their name.
    let mut memories = 0;
    let remembered = crate::syn::memory::all(&db)
        .map(|all| {
            memories = all.len();
            crate::syn::memory::memory_block(&all, crate::syn::memory::MEMORY_BUDGET_CHARS)
        })
        .unwrap_or_else(|e| {
            // Best effort: an unreadable memory store is a reason to answer
            // without it, not a reason to refuse the message.
            log::warn!("[Syn] Could not read memories: {e}");
            None
        });

    // The skill index, on the same terms. Only what the user enabled is
    // named, because a name in this list is an invitation.
    let skills = crate::syn::skill::all_here(&db, vault_path).unwrap_or_else(|e| {
        log::warn!("[Syn] Could not read skills: {e}");
        Vec::new()
    });
    let skill_index = crate::syn::skill::index_block(&skills, crate::syn::skill::INDEX_BUDGET_CHARS);

    // Is this a question the index already answers? Decided here, on the
    // same lock as everything else, and the query is run *now* rather than
    // asked for by the model — which is the whole of the instant tempo.
    let counted = crate::syn::tempo::countable_types(&db)
        .ok()
        .and_then(|types| crate::syn::tempo::of(question, &types))
        .and_then(|instant| {
            let found = db.run_node_query(&crate::syn::tempo::query_for(&instant)).ok()?;
            let sample = crate::syn::tempo::sample(&found);
            Some(crate::syn::tempo::block(&instant, found.total, &sample))
        });

    // The one skill whose own description clearly fits the question, its steps
    // put in front of the model instead of waiting for it to call `load_skill`
    // — which it did in none of seventeen runs. Not for a counted turn: its
    // answer is already in the prompt, and steps for something else would
    // argue with it. See `skill::chosen_for`.
    let chosen_skill = match counted {
        Some(_) => None,
        None => crate::syn::skill::chosen_for(&skills, question).map(crate::syn::skill::chosen_block),
    };

    // The open thread, if the question came from inside one. Read on this
    // lock with everything else, and best-effort for the same reason: a
    // thread that has been trashed since the window remembered it is a
    // reason to answer without it, not a reason to refuse the message.
    let thread_block = request
        .focus
        .as_ref()
        .and_then(|f| f.thread.as_deref())
        .and_then(|id| crate::syn::thread::get(&db, id))
        .map(|t| t.block());

    // Timed, because it is the one wait between pressing send and the first
    // token that nobody can see happening. See `Run::retrieval_ms`.
    let retrieval_started = std::time::Instant::now();
    let (retrieval, context, retrieval_ms) = if settings.rag_enabled {
        let retrieval = rag::retrieve_context(&db, question, history, &config)?;
        let context = rag::format_context(&retrieval);
        (retrieval, context, Some(retrieval_started.elapsed().as_millis() as u64))
    } else {
        (
            crate::models::syn::RetrievalResult {
                context_chunks: Vec::new(),
                total_tokens_estimate: 0,
                sources: Vec::new(),
            },
            String::new(),
            None,
        )
    };

    // Asked here, under the lock: whether a file had words read out of it is a
    // question for the index.
    let read_untrusted = retrieved_untrusted(&db, &retrieval.context_chunks);

    Ok(Gathered { retrieval, context, remembered, skill_index, chosen_skill, thread_block, counted, timeline_block, memories, retrieval_ms, read_untrusted })
}

/// Steps 5 and 6: the system prompt, assembled from its parts, then the
/// conversation after it. The system prompt is not saved to the conversation
/// file — it is rebuilt each time.
///
/// The custom instructions used to be prepended by hand, after the prompt had
/// already been built. They are a section of the plan now, so there is one
/// place that knows what the prompt is made of — and one place that can report
/// on it, which is what `syn_preview_prompt` reads.
fn messages_for<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    vault_path: &str,
    settings: &SynSettings,
    request: &SynChatRequest,
    surface: crate::syn::surface::Surface,
    gathered: &Gathered,
    history: &[SynMessage],
) -> (Vec<SynMessage>, crate::syn::stats::Carried) {
    let standing = standing_instructions(app, vault_path, settings);
    // What is on screen includes the browsing pane, and the front end cannot
    // see it — it is a webview of the operating system's, beside the app rather
    // than inside it. Filled in here, where the app handle is.
    //
    // Only for a question asked in the app. From anywhere else the pane is on a
    // screen the person is not looking at, and telling the model what it shows
    // would answer a question about a page they cannot see.
    let focus = match surface {
        crate::syn::surface::Surface::App => {
            crate::syn::focus::with_the_pane(request.focus.clone(), crate::syn::pane::showing(app))
        }
        _ => request.focus.clone(),
    };
    let plan = PromptPlan::for_chat(ChatPrompt {
        context: &gathered.context,
        custom: standing.as_deref(),
        skills: gathered.skill_index.as_deref(),
        memory: gathered.remembered.as_deref(),
        focus: focus.as_ref(),
        thread: gathered.thread_block.as_deref(),
        // Sent, at last. It was computed and dropped here since f39f99e while
        // `instant` still took the tools away, so a count question got one
        // round with neither the number nor a way to find it.
        counted: gathered.counted.as_deref(),
        timeline: gathered.timeline_block.as_deref(),
        budget_chars: DEFAULT_BUDGET_CHARS,
    })
    .with_surface(surface)
    // Asked before this run registers, so it lists only the others.
    .with_underway(&crate::syn::engine::underway(&request.conversation_id))
    .with_chosen_skill(gathered.chosen_skill.as_deref());
    // Measured off the plan as it goes out, after every `fit`, because the
    // prompt is rebuilt each turn and kept nowhere. See `Run::memory_lines_sent`.
    let carried = crate::syn::stats::Carried::of(&plan, gathered.memories, gathered.retrieval_ms);
    let system_prompt = plan.render();

    let mut messages = vec![SynMessage {
        id: "system".to_string(),
        role: "system".to_string(),
        content: system_prompt,
        model: None,
        timestamp: chrono::Utc::now().to_rfc3339(),
        tokens: None,
        duration_ms: None,
        sources: None,
        footing: None,
        tool_calls_log: None,
        images: None,
        plan: None,
    }];
    messages.extend(history.iter().cloned());

    // Plan first, said where the model is looking: beside the question, not in
    // the system prompt, so the cached half stays the same whichever way the
    // turn is asked. Only in what is sent — the file keeps the question as the
    // person wrote it.
    if request.plan_only {
        if let Some(question) = messages.iter_mut().rev().find(|m| m.role == "user") {
            question.content.push_str(PLAN_FIRST);
        }
    }
    (messages, carried)
}

/// What a plan-first question carries to the model.
const PLAN_FIRST: &str = "\n\n[Plan first. Look at whatever you need, then write the steps \
     with `update_plan` and say what each would change. Nothing that changes anything will run \
     in this turn: the user reads the plan and approves it, and then you carry it out.]";

/// Step 8's record, before anything is driven: the run, and the call it is
/// carrying on with if it is carrying on.
///
/// `carried` is what the prompt measured in step 6 held; it is written onto
/// the run here, before anything is driven, so the first save records it.
///
/// The run is the record: the goal in the user's own words, the ceilings this
/// request may not exceed, and a transcript written as it happens. It survives
/// the app being closed, which the local variables it replaced did not — so a
/// request that fails now leaves something to read rather than nothing at all.
#[allow(clippy::too_many_arguments)]
fn start_run<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    vault_path: &str,
    settings: &SynSettings,
    request: &SynChatRequest,
    surface: crate::syn::surface::Surface,
    question: &str,
    instant: bool,
    carried: crate::syn::stats::Carried,
    stopped: Option<Run>,
) -> (Run, Option<crate::models::syn::ToolCall>) {
    // The whole budget, instant or not: a count that was not the answer goes
    // on looking, and it needs the rounds to. See `syn::tempo`.
    let budget = Budget::from_settings(settings);

    // What the stopped run was about to do, which is the thing the user just
    // gave permission for. Read off that run rather than worked out again — see
    // `run::Run::pending_call` for the transcript that made this necessary.
    let resume_call = stopped.as_ref().and_then(|s| s.pending_call.clone());

    // The goal is the question as typed, and the run is written to
    // `Syn/runs`, which syncs. A password in it is hidden the way
    // `save_conversation` hides it in the conversation — the model never sees
    // it either (`provider::guarded`), so nothing here needs the real text.
    let (goal, _) = crate::safe::bridge::redact(question);
    let mut run = Run::new(goal, Some(request.conversation_id.clone()), budget);
    run.tempo = if instant {
        crate::syn::tempo::Tempo::Instant
    } else {
        crate::syn::tempo::Tempo::Working
    };
    // Before `drive`, which is where it narrows the tools. See `syn::surface`.
    run.surface = surface;
    // What set it going: a person, or a schedule they made.
    if surface == crate::syn::surface::Surface::Routine {
        run.trigger = crate::syn::run::Trigger::Schedule;
    }
    // A plan being written stays a plan being written when it stops to ask:
    // answering "only this time" to a read is not approving the plan. Nothing
    // on the screen sends `plan_only` with an answer, so it is read off the
    // run being carried on. See `Run::plan_only`.
    run.plan_only = request.plan_only;
    if let Some(stopped) = stopped.as_ref() {
        carry_over(&mut run, stopped);
    }
    // Carrying on from a run that had read something is carrying on as one.
    // See `syn::taint`.
    run.read_untrusted = stopped.as_ref().is_some_and(|s| s.read_untrusted);
    run.read_from = stopped.as_ref().map(|s| s.read_from.clone()).unwrap_or_default();
    // And from where it was: the engine replays what it had done. See
    // `run::replay`.
    run.resumed_from = stopped.as_ref().map(|s| s.id.clone());
    // What the prompt carried, so "does memory reach the model" is a question
    // the runs can answer. Before `drive`, whose first save writes it down.
    carried.write_onto(&mut run);

    // Said before the work starts, not after: somebody who is about to wait
    // should know they are about to wait.
    if let Err(e) = app.emit(
        "syn-tempo",
        serde_json::json!({
            "conversation_id": request.conversation_id,
            "tempo": run.tempo,
        }),
    ) {
        log::error!("Failed to emit syn-tempo: {e}");
    }
    // Which piece of work this served, so that "do threads do anything" is a
    // question the runs can answer. See `thread::usage`.
    run.thread = request.focus.as_ref().and_then(|f| f.thread.clone());
    crate::syn::run::prune_runs(vault_path);

    (run, resume_call)
}

/// What a run carrying on after a question takes from the one that asked.
///
/// The call it was about to make is not enough on its own: a plan being written
/// stays a plan being written — answering "only this time" to a read is not
/// approving the plan, and nothing on the screen sends `plan_only` with an
/// answer — and the links it had seen and the tools it had loaded are what let
/// the permission just given be used. See `Run::plan_only`,
/// `Run::destinations`, `Run::tool_groups`.
fn carry_over(run: &mut Run, stopped: &Run) {
    run.plan_only |= stopped.plan_only;
    run.plan = stopped.plan.clone();
    run.read_untrusted |= stopped.read_untrusted;
    for origin in &stopped.read_from {
        if !run.read_from.contains(origin) {
            run.read_from.push(origin.clone());
        }
    }
    run.destinations = stopped.destinations.clone();
    run.tool_groups = stopped.tool_groups.clone();
    // The plan and what the person decided of it: the requests approved are
    // sent from the run that carries on. See `syn::writes`.
    if run.writes.is_none() {
        run.writes = stopped.writes.clone();
    }
    // What it held for the person: shown when the work it is part of is done.
    // See `syn::changes`.
    if run.changes.is_none() {
        run.changes = stopped.changes.clone();
    }
    // The connector it asked about, and whether the person said no to it:
    // the replayed `connector_connect` is answered from these.
    run.pending_connector = stopped.pending_connector.clone();
    run.declined_connector = stopped.declined_connector.clone();
    run.approved_in_work = stopped.approved_in_work.clone();
    run.resumed_from = Some(stopped.id.clone());
    // The rest of the round it stopped in, made after the call it was asked
    // about. See `Run::pending_rest`.
    if stopped.pending_call.is_some() {
        run.pending_rest = stopped.pending_rest.clone();
    }
}

/// Step 9: what the answer turned out to be standing on.
///
/// Retrieved sources go under the answer only when no tool was used — when
/// tools were used, their results are more precise than retrieval, so showing
/// both is noise — unless the answer cites one by number, and only under an
/// answer. Cited sources stand first either way. A run that stopped to ask
/// permission has nothing to stand on yet, and it was getting ten retrieved
/// notes pinned under an empty bubble; when the resumed run then failed, that
/// bubble was all the conversation kept.
///
/// The footing is decided from the transcript and the tempo, both already
/// written down — nothing asks the model what it thinks it knew (see
/// `syn::footing`). Onto both the run, so "how often was Syn guessing" stays
/// answerable after the conversation is deleted, and the message, so the mark
/// is there when the conversation is reopened tomorrow. Only for a turn that
/// produced an answer: a footing is a statement about what an answer stood on,
/// and marking consent stops was the first thing writing it down revealed —
/// four of six runs in one conversation, each tallied as an answer never given.
/// The emptiness of the reply is the test rather than the run's state, because
/// a run can end in several ways with nothing said and each means the same.
fn settle(
    run: &mut Run,
    answer: &mut SynMessage,
    retrieval: crate::models::syn::RetrievalResult,
    conversation_id: &str,
) {
    let used_tools = answer.tool_calls_log.as_ref().is_some_and(|l| !l.is_empty());
    let answered = !answer.content.trim().is_empty();

    // Read before the move below. `answer.sources` is only filled in when no
    // tool was used, so asking the message afterwards would report zero
    // retrieved for precisely the runs that had the most to stand on.
    let retrieved = retrieval.sources.len();
    let retrieved_ids: Vec<String> = retrieval.sources.iter().map(|source| source.id.clone()).collect();

    // What the answer cites, read back into sources. Retrieved context goes to
    // the model numbered (`rag::format_context`), and an answer that cites
    // `[2]` has said which of the ten it stood on — so that one leads, and
    // with tools, where retrieval used to be left off entirely because the
    // tools were more precise, a source the answer cited still stands under
    // it. The numbers in the answer move with their sources; nothing else in
    // it does. See `answer::cited_first`.
    if answered && !retrieval.sources.is_empty() {
        let count = retrieval.sources.len();
        let cited = crate::syn::answer::citations_in(&answer.content);
        let unknown = crate::syn::answer::uncited_numbers(&answer.content, count);

        let (shown, moved) =
            crate::syn::answer::cited_first(retrieval.sources, &cited, !used_tools);
        answer.content = crate::syn::answer::renumbered(&answer.content, &moved);
        if !shown.is_empty() {
            // Before what the tools brought, which follows unnumbered.
            let mut sources = shown;
            sources.extend(answer.sources.take().unwrap_or_default());
            answer.sources = Some(sources);
        }

        // Flagged the way an invented address is: named under the answer and
        // on the run, and the sentence left where it is.
        if !unknown.is_empty() {
            log::warn!("[Syn] The answer cites {unknown:?}, and {count} source(s) were given");
            run.note(
                run.spent.iterations,
                format!(
                    "the answer cites {} and only {count} source(s) were given",
                    unknown.iter().map(|n| format!("[{n}]")).collect::<Vec<_>>().join(", ")
                ),
            );
            answer.content.push_str(&crate::syn::answer::citation_warning(&unknown, count));
        }
    }

    if answered {
        // The work is finished, so a "just this once" said during it stops
        // standing. The next question is new work and is asked about again —
        // which is the whole difference between that answer and `Always`.
        crate::syn::consent::work_is_done(conversation_id);

        let footing = crate::syn::footing::of(run, &crate::syn::footing::Evidence { retrieved });
        run.footing = Some(footing);
        run.retrieved = Some(retrieved_ids);
        answer.footing = Some(footing);
    }
}

/// Step 10: the answer, into the conversation file.
///
/// Into the file as it is now, not as it was read at step 2: another turn may
/// have been written while this one ran. Read back and written under the lock,
/// so two answers finishing together cannot erase each other.
#[allow(clippy::too_many_arguments)]
async fn write_turn(
    vault_path: &str,
    request: &SynChatRequest,
    surface: crate::syn::surface::Surface,
    read_earlier: SynConversationFull,
    turn: Turn,
    answer: &SynMessage,
    model: &str,
    settings: &SynSettings,
    steered: &[String],
) -> Result<SynConversationFull, AppError> {
    let held = conversation::hold(&request.conversation_id).await;
    let mut conv = match conversation::get_conversation(vault_path, &request.conversation_id) {
        Ok(mut latest) => {
            conversation::place_turn(&mut latest.messages, turn.asked, answer.clone(), turn.placeholder.as_deref());
            latest
        }
        // Gone meanwhile — deleted from the app. Written back as this run saw
        // it, which is what every send did before turns could overlap.
        Err(e) => {
            log::warn!("[Syn] Writing the conversation back as it was read: {e}");
            let mut conv = read_earlier;
            conv.messages.push(answer.clone());
            conv
        }
    };

    // What the person said while it worked, before the answer that took it in.
    if !steered.is_empty() {
        let at = conv.messages.iter().position(|m| m.id == answer.id).unwrap_or(conv.messages.len());
        for (i, text) in steered.iter().enumerate() {
            conv.messages.insert(at + i, SynMessage {
                id: uuid::Uuid::new_v4().to_string(),
                role: "user".to_string(),
                content: text.clone(),
                model: None,
                timestamp: answer.timestamp.clone(),
                tokens: None,
                duration_ms: None,
                sources: None,
                footing: None,
                tool_calls_log: None,
                images: None,
                plan: None,
            });
        }
    }

    // Record what answered, so the conversation keeps using it — and record
    // the provider with it, since the name alone does not identify a model.
    // Rewritten rather than only filled in: a conversation that has just
    // switched provider must not keep pointing at the old one's model.
    conv.meta.model = Some(model.to_string());
    conv.meta.provider = Some(settings.provider);
    conv.meta.message_count = conv.messages.len();

    // Auto-generate a title on the first exchange. Only in the app: a
    // conversation from another surface is one stream of everything sent from
    // there, already named for it when it was made; its first message ("chào")
    // would name nothing that follows.
    let is_first_exchange = conv.messages.iter().filter(|m| m.role == "user").count() == 1;
    if is_first_exchange && surface == crate::syn::surface::Surface::App {
        conv.meta.title = conversation::auto_title(&turn.question);
    }

    conversation::save_conversation(vault_path, &conv)?;
    // Written, so the next send may write. Released here rather than at the end
    // of the caller: what follows is background work that never touches the
    // conversation, and one piece of it can wait on the keychain.
    drop(held);
    Ok(conv)
}

/// Step 12: check what the person said against their open tasks, and tick,
/// move or cancel the ones it settles — then say so in the conversation, and
/// on the phone when that is where they said it. See `syn::upkeep`.
///
/// Spawned, like `reflect_after`: the person has their answer already. Not for
/// a run that did not finish, nor for a routine, which nobody is talking in.
/// No request at all when nothing is open.
#[allow(clippy::too_many_arguments)]
async fn keep_up_after<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    state: &crate::db::DbState,
    vault_path: &str,
    settings: &SynSettings,
    model: &str,
    question: &str,
    assistant_message: &SynMessage,
    conv: &SynConversationFull,
    run: &Run,
    conversation_id: &str,
    surface: crate::syn::surface::Surface,
) {
    use crate::syn::surface::Surface;
    if !settings.task_upkeep || run.state != crate::syn::run::RunState::Done || !surface.someone_answers() {
        return;
    }
    let now = chrono::Local::now().naive_local();
    let books = match state.lock() {
        Ok(db) => crate::syn::upkeep::Books {
            tasks: crate::syn::upkeep::open_tasks(&db, now.date()),
            debts: crate::syn::upkeep::open_debts(&db),
            people: crate::syn::upkeep::people_named(&db, question),
        },
        Err(_) => return,
    };
    if books.is_empty() {
        return;
    }
    let provider = provider_for(app, settings).await;
    let app = app.clone();
    let vault = vault_path.to_string();
    let model = model.to_string();
    let num_ctx = settings.num_ctx;
    let asked = question.to_string();
    let answered = assistant_message.content.clone();
    let calls = assistant_message.tool_calls_log.clone().unwrap_or_default();
    let run_id = run.id.clone();
    let conversation_id = conversation_id.to_string();
    // A reminder sent to the phone is in the conversation as Syn's, and "rồi"
    // is an answer to it. See `telegram::remind`.
    let before = crate::syn::upkeep::just_before(&conv.messages, &assistant_message.id);

    tauri::async_runtime::spawn(async move {
        use tauri::{Emitter, Manager};
        let decided = crate::syn::upkeep::look_back(
            provider.as_ref(),
            &model,
            num_ctx,
            &before,
            &asked,
            &calls,
            &answered,
            &books,
            now,
        )
        .await;
        if decided.is_empty() {
            log::info!("[Syn Upkeep] Nothing on the list changed (run {run_id})");
            return;
        }

        let db = app.state::<crate::db::DbState>();
        let ctx = crate::syn::tools::ToolContext { db: db.inner(), vault_path: &vault, app: &app, run_id: Some(&run_id), model: None };
        let mut applied = Vec::new();
        let mut log_calls = Vec::new();
        for d in decided {
            let (tool, args) = d.call();
            let said = crate::syn::tools::execute_tool(&ctx, tool, &args);
            let ok = said.as_deref().is_ok_and(crate::syn::upkeep::written);
            crate::syn::audit::record_best_effort_detailed(
                &vault,
                &run_id,
                tool,
                &crate::syn::consent::Capability::VaultWrite,
                if ok { crate::syn::audit::Outcome::Done } else { crate::syn::audit::Outcome::Failed },
                surface,
                Some(&format!("upkeep: {} — \"{}\"", d.title(), d.said)),
            );
            match said {
                Ok(preview) if ok => {
                    log_calls.push(crate::models::syn::SynToolCallEvent {
                        conversation_id: conversation_id.clone(),
                        tool_name: tool.into(),
                        tool_args: args,
                        result_preview: preview,
                        iteration: 0,
                    });
                    applied.push(d);
                }
                Ok(preview) => log::warn!("[Syn Upkeep] {} was not changed: {preview}", d.title()),
                Err(e) => log::warn!("[Syn Upkeep] {} was not changed: {e}", d.title()),
            }
        }
        if applied.is_empty() {
            return;
        }
        log::info!("[Syn Upkeep] Changed {} task(s) (run {run_id})", applied.len());

        let vietnamese = crate::syn::upkeep::vietnamese_here();
        let (heading, lines) = crate::syn::upkeep::told(&applied, vietnamese, |t| format!("[[{t}]]"));
        let message = SynMessage {
            id: uuid::Uuid::new_v4().to_string(),
            role: "assistant".to_string(),
            content: format!("**{heading}**\n\n{}", lines.iter().map(|l| format!("- {l}")).collect::<Vec<_>>().join("\n")),
            model: Some(model.clone()),
            timestamp: chrono::Utc::now().to_rfc3339(),
            tokens: None,
            duration_ms: None,
            sources: None,
            footing: None,
            tool_calls_log: Some(log_calls),
            images: None,
            plan: None,
        };

        // Into the conversation, after whatever is there by now, so the next
        // message — "nhầm rồi, mở lại" — has it to refer to.
        {
            let held = conversation::hold(&conversation_id).await;
            match conversation::get_conversation(&vault, &conversation_id) {
                Ok(mut conv) => {
                    conv.messages.push(message.clone());
                    conv.meta.message_count = conv.messages.len();
                    if let Err(e) = conversation::save_conversation(&vault, &conv) {
                        log::warn!("[Syn Upkeep] Could not write the note into the conversation: {e}");
                    }
                }
                Err(e) => log::warn!("[Syn Upkeep] The conversation is gone: {e}"),
            }
            drop(held);
        }
        let _ = app.emit("syn-upkeep", serde_json::json!({ "conversation_id": conversation_id, "message": message }));

        // And to the phone, when that is where it was said.
        if surface == Surface::Telegram {
            if let Some(real) = (&app as &dyn std::any::Any).downcast_ref::<tauri::AppHandle>() {
                let (heading, lines) = crate::syn::upkeep::told(&applied, vietnamese, str::to_string);
                let body = lines.iter().map(|l| format!("- {l}")).collect::<Vec<_>>().join("\n");
                if !crate::syn::telegram::remind::queue_answer(real, &format!("upkeep:{run_id}"), &heading, &body, false) {
                    log::info!("[Syn Upkeep] Not sent to the phone: no paired chat, or reminders to it are off");
                }
            }
        }
    });
}

/// Step 11: look back at the exchange and propose what might be worth keeping.
///
/// Everything here is spawned rather than awaited. The user has their answer —
/// it streamed while the run was driving — and making them wait another second
/// or two for a background suggestion would be charging them for a feature
/// that is supposed to cost them nothing but tokens.
///
/// Only for a run that finished. A cancelled or failed exchange is not evidence
/// of anything, and reflecting on one would propose memories drawn from work
/// the user stopped.
#[allow(clippy::too_many_arguments)]
async fn reflect_after<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    state: &crate::db::DbState,
    vault_path: &str,
    settings: &SynSettings,
    model: &str,
    question: &str,
    assistant_message: &SynMessage,
    conv: &SynConversationFull,
    run: &Run,
    conversation_id: &str,
) {
    if settings.memory_reflection && run.state == crate::syn::run::RunState::Done {
        let provider = provider_for(app, settings).await;
        let vault = vault_path.to_string();
        let model_name = model.to_string();
        let asked = question.to_string();
        let answered = assistant_message.content.clone();
        // Decided here, where the conversation is in hand: a correction needs
        // something to correct, and only this side knows whether the assistant
        // had already replied. See `syn::correction`.
        let corrected = crate::syn::correction::looks_like_one(
            &asked,
            conv.messages.iter().any(|m| m.role == "assistant"),
        );
        let run_id = run.id.clone();
        let conversation_id = conversation_id.to_string();
        let num_ctx = settings.num_ctx;
        // Read before spawning: the state guard is not `Send`, and the memories
        // are what the reflector is told not to propose again.
        let existing = state
            .lock()
            .ok()
            .and_then(|db| crate::syn::memory::all(&db).ok())
            .unwrap_or_default();

        tauri::async_runtime::spawn(async move {
            let proposals = crate::syn::reflect::reflect(
                provider.as_ref(),
                &model_name,
                num_ctx,
                &asked,
                &answered,
                &existing,
                &run_id,
                Some(&conversation_id),
                corrected,
            )
            .await;

            // Every outcome says something, including the empty one. Silence
            // used to mean either "it ran and found nothing worth keeping" —
            // which the reflection prompt calls the normal answer — or "it
            // never ran at all", and those two look identical from outside
            // while meaning opposite things. A quiet feature that cannot be
            // told apart from a dead one is a feature nobody can debug.
            //
            // Nothing-proposed and everything-was-a-duplicate are also kept
            // apart. `proposal::add` dedups against the queue only — not
            // against memories already saved, which the reflection prompt
            // handles by listing them and asking for neither again. So a run
            // that proposes two things and queues none is re-suggesting what
            // the user has not answered yet, which is worth seeing rather than
            // hiding behind the same zero.
            let proposed = proposals.len();
            match crate::syn::proposal::add(&vault, proposals) {
                Ok(0) if proposed == 0 => {
                    log::info!("[Syn] Reflection ran, proposed nothing (run {run_id})");
                }
                Ok(0) => log::info!(
                    "[Syn] Reflection proposed {proposed} thing(s), all already in the \
                     queue (run {run_id})"
                ),
                Ok(n) => log::info!(
                    "[Syn] Reflection proposed {n} thing(s) to remember (run {run_id})"
                ),
                Err(e) => log::warn!("[Syn] Could not queue proposals: {e}"),
            }
        });
        // A run that followed a skill and still went wrong may have something to
        // teach that skill. Whether it did is a fact on the transcript — a
        // failed call, or a ceiling — so nothing is asked of the model unless
        // there is. So is the other way a skill goes wrong: the person answering
        // the turn that followed it with "không phải…". `correction` already
        // decided that this message is one; what they said is the evidence, and
        // the skill is the one the turn before this followed.
        let revise = match crate::syn::skill::skill_that_struggled(run) {
            Some(name) => Some((name, run.goal.clone(), crate::syn::skill::what_went_wrong(run))),
            None if corrected => run
                .conversation_id
                .as_deref()
                .and_then(|c| crate::syn::run::previous_in(vault_path, c, &run.id))
                .and_then(|before| {
                    crate::syn::skill::followed(&before).map(|name| {
                        let said = format!("- the person answered what it gave them with: \"{}\"", question.trim());
                        (name, before.goal.clone(), said)
                    })
                }),
            None => None,
        };
        if let Some((name, goal, went_wrong)) = revise {
            let struggling = state
                .lock()
                .ok()
                .and_then(|db| crate::syn::skill::all(&db).ok())
                .unwrap_or_default()
                .into_iter()
                .find(|s| s.name.trim().to_lowercase() == name.trim().to_lowercase())
                // One pending revision at a time. A second proposal on top of an
                // unread one is a queue nobody asked for, and the user would be
                // reviewing a change to a change.
                .filter(|s| s.pending_revision.is_none());

            if let Some(skill) = struggling {
                let provider = provider_for(app, settings).await;
                let vault = vault_path.to_string();
                let model_name = model.to_string();
                let num_ctx = settings.num_ctx;
                let app_handle = app.clone();

                tauri::async_runtime::spawn(async move {
                    let Some(draft) = crate::syn::reflect::suggest_revision(
                        provider.as_ref(),
                        &model_name,
                        num_ctx,
                        &skill.name,
                        &skill.body,
                        &went_wrong,
                        &goal,
                    )
                    .await
                    else {
                        return;
                    };
                    if let Err(e) = stage_revision(&app_handle, &vault, &skill.id, &draft) {
                        log::warn!("[Syn] Could not stage a revision for `{}`: {e}", skill.name);
                        return;
                    }
                    log::info!(
                        "[Syn] Proposed a revision to `{}`, waiting to be read",
                        skill.name
                    );
                });
            }
        }

        // A job that may be worth writing down. See `learn_a_skill`.
        //
        // Gated on the same switch as memory reflection. They are two jobs and
        // will want two switches, but adding a settings field is a migration
        // across both languages and this is the wrong change to bundle it with.
        // Stated rather than hidden: turning off reflection turns off both.
        let waiting = state
            .lock()
            .map(|db| crate::syn::drafting::waiting(&db).len())
            .unwrap_or(0);
        if waiting >= crate::syn::skill::MAX_WAITING {
            log::info!(
                "[Syn] Skill learning skipped: {waiting} suggested skills are still waiting for an answer (run {})",
                run.id
            );
        } else {
            let taken: Vec<String> = state
                .lock()
                .ok()
                .and_then(|db| crate::syn::skill::all(&db).ok())
                .unwrap_or_default()
                .into_iter()
                .map(|s| s.name)
                .collect();
            let app_handle = app.clone();
            let vault = vault_path.to_string();
            let settings = settings.clone();
            let model_name = model.to_string();
            let this_run = run.clone();
            tauri::async_runtime::spawn(async move {
                learn_a_skill(&app_handle, &vault, &settings, &model_name, &this_run, &taken).await;
            });
        }
    } else {
        log::info!(
            "[Syn] Reflection skipped: {}",
            if settings.memory_reflection {
                "the run did not finish"
            } else {
                "turned off in settings"
            }
        );
    }

}

/// What a run showed Syn how to do, if anything, written up as a skill and put
/// on a card under the answer.
///
/// Three ways of seeing a job, each decided by arithmetic before any model is
/// asked, so the great majority of runs — which repeat nothing and found
/// nothing hard — cost nothing here. At most one per run, surest first:
///
/// 1. the same calls twice in this run (`skill::repeated_chain`);
/// 2. the same calls in runs on other days (`skill::chain_across_runs`),
///    the habit nothing could see while only one run was read;
/// 3. a way found after getting it wrong (`skill::hard_won`).
///
/// Spawned rather than awaited by the caller: the second reads every run on
/// disk, two hundred files the person should not wait on for their answer.
async fn learn_a_skill<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    vault: &str,
    settings: &SynSettings,
    model: &str,
    run: &Run,
    taken: &[String],
) {
    use crate::syn::skill;

    enum Seen {
        Twice(Vec<String>),
        Habit(Vec<String>, Box<Run>),
        HardWon,
    }

    let proposed = skill::proposed_chains(vault);
    let seen = if let Some(chain) = skill::repeated_chain(run).filter(|c| !proposed.contains(c)) {
        Seen::Twice(chain)
    } else {
        let all = crate::syn::run::load_all(vault).unwrap_or_default();
        let habit = skill::chain_across_runs(run, &all)
            .filter(|(chain, _)| !skill::already_covered(&proposed, chain))
            .map(|(chain, earlier)| (chain, Box::new(earlier.clone())));
        match habit {
            Some((chain, earlier)) => Seen::Habit(chain, earlier),
            None if skill::hard_won(run) && !proposed.contains(&skill::hard_won_key(run)) => Seen::HardWon,
            None => {
                log::info!("[Syn] Skill learning: nothing repeated, no habit, nothing hard won (run {})", run.id);
                return;
            }
        }
    };

    let provider = provider_for(app, settings).await;
    let (source, chain, recipe, key, draft) = match seen {
        Seen::Twice(chain) => {
            let recipe = crate::syn::drafting::recipe_from_run(run, &chain);
            let draft = crate::syn::reflect::suggest_skill(provider.as_ref(), model, settings.num_ctx, &run.goal, &chain, taken).await;
            ("repeated in one run", chain.clone(), recipe, chain, draft)
        }
        Seen::Habit(chain, earlier) => {
            let recipe = crate::syn::drafting::recipe_across_runs(&earlier, run, &chain);
            let draft = crate::syn::reflect::suggest_skill(provider.as_ref(), model, settings.num_ctx, &run.goal, &chain, taken).await;
            ("repeated on other days", chain.clone(), recipe, chain, draft)
        }
        Seen::HardWon => {
            let tried = skill::what_was_tried(run);
            let draft =
                crate::syn::reflect::suggest_from_hard_won(provider.as_ref(), model, settings.num_ctx, &run.goal, &tried, taken).await;
            ("hard won", skill::calls_of(run), None, skill::hard_won_key(run), draft)
        }
    };

    let Some(draft) = draft else {
        // Recorded even so. The model looked at this shape and said no; asking
        // it again on the next identical run would spend the same tokens for
        // the same answer.
        let _ = skill::remember_proposed(vault, &key);
        log::info!("[Syn] Skill learning: a job {source} was not worth a skill (run {})", run.id);
        return;
    };

    let written = match write_suggested_skill(
        app,
        vault,
        &draft,
        &chain,
        Some(&run.id),
        recipe.as_ref(),
        run.conversation_id.as_deref(),
    ) {
        Ok(id) => id,
        Err(e) => {
            log::warn!("[Syn] Could not write the suggested skill: {e}");
            return;
        }
    };
    // Its card, under the answer that did the job.
    if let Some(id) = written {
        use tauri::Manager;
        let state = app.state::<crate::db::DbState>();
        let proposals: Vec<crate::syn::drafting::Proposal> = state
            .lock()
            .map(|db| crate::syn::drafting::waiting(&db).into_iter().filter(|p| p.skill_id == id).collect())
            .unwrap_or_default();
        if !proposals.is_empty() {
            let _ = app.emit(
                crate::syn::drafting::EVENT,
                serde_json::json!({ "conversation_id": run.conversation_id, "skills": proposals }),
            );
        }
    }
    let _ = skill::remember_proposed(vault, &key);
    log::info!("[Syn] Suggested a skill `{}` ({source}), turned off until reviewed", draft.name);
}

/// Run one routine now, and hand over what it found. See `syn::routine`.
///
/// `slot` is the scheduled time it is running for, written down *before* the
/// run so the next tick does not start it again; `None` for "run it now" from
/// the screen, which records nothing and does not count as the day's run.
///
/// The result goes where the person will look: the routine's own conversation
/// (made on its first run), Syn's work, a notification in the app — and the
/// operating system's, because this is something they asked for at a time
/// they chose, which is what earns an interruption — and the phone when the
/// routine asks for it. A run that stopped for permission says so instead.
pub async fn run_routine(
    app: &tauri::AppHandle,
    vault_path: &str,
    mut routine: crate::syn::routine::Routine,
    slot: Option<String>,
) -> Result<(), AppError> {
    // Where it goes, made on first use and remembered.
    let conversation_id = match routine
        .conversation_id
        .clone()
        .filter(|id| conversation::get_conversation(vault_path, id).is_ok())
    {
        Some(id) => id,
        None => conversation::create_conversation(vault_path, Some(routine.name.clone()))?.id,
    };
    routine.conversation_id = Some(conversation_id.clone());

    // Written down before it runs: a run can take minutes, and the loop wakes
    // every one of them.
    let mut book = crate::syn::routine::load(vault_path);
    if let Some(kept) = book.routines.iter_mut().find(|r| r.id == routine.id) {
        kept.conversation_id = Some(conversation_id.clone());
    }
    if let Some(slot) = &slot {
        book.last_slot.insert(routine.id.clone(), slot.clone());
    }
    crate::syn::routine::save(vault_path, &book)?;

    let now = chrono::Local::now().naive_local();
    let heard = crate::syn::routine::heard_today(vault_path, now.date(), &book.routines);
    let request = SynChatRequest {
        conversation_id: conversation_id.clone(),
        message: crate::syn::routine::question(&routine, now, &heard),
        model: None,
        temperature: None,
        images: None,
        focus: None,
        resume_run: None,
        replacing: None,
        plan_only: false,
    };
    log::info!("[Syn] Running routine \"{}\"", routine.name);
    let answer = match send_message_inner(app, vault_path, request, crate::syn::surface::Surface::Routine).await {
        Ok(answer) => answer,
        Err(e) => {
            // Said where the result would have been. The slot is already
            // spent — running it again an hour late is the surprise the slot
            // exists to prevent — so the person has to know it did not happen:
            // a morning brief that silently never came reads as there being
            // nothing to say.
            let title = format!("Syn: {}", routine.name);
            let text = format!("This routine could not run: {e}");
            tell_about_routine(app, vault_path, &conversation_id, &title, &text);
            return Err(e);
        }
    };

    // Stopped to ask — for permission, or *which one* — rather than answered.
    // Read off the run, not the reply: a "which one" comes with words.
    let waiting = answer.content.trim().is_empty()
        || crate::syn::run::latest_for(vault_path, &conversation_id).is_some_and(|r| crate::syn::run::is_waiting(&r));
    // Asked to stay quiet on a day like today, and it is one: nothing is shown
    // or sent. Logged, and in its own conversation, so a routine that never
    // speaks can still be seen to have run. See `routine::QUIET`.
    if !waiting && crate::syn::routine::is_quiet(&answer.content) {
        log::info!("[Syn] Routine \"{}\" ran and had nothing to say today", routine.name);
        return Ok(());
    }
    let (title, text) = if waiting {
        (
            format!("Syn: {}", routine.name),
            "Syn stopped to ask you something before it can finish this routine. Open the conversation to answer."
                .to_string(),
        )
    } else {
        let first: String = answer.content.chars().take(280).collect();
        (format!("Syn: {}", routine.name), first)
    };
    tell_about_routine(app, vault_path, &conversation_id, &title, &text);

    #[cfg(desktop)]
    if routine.to_phone && !waiting {
        let key = format!("routine:{}:{}", routine.id, slot.as_deref().unwrap_or("now"));
        if !crate::syn::telegram::remind::queue_answer(app, &key, &routine.name, &answer.content, true) {
            log::info!("[Syn] Routine \"{}\" asked for the phone, and no phone is paired", routine.name);
        }
    }
    Ok(())
}

/// A routine's outcome, in the app's messages and the operating system's.
fn tell_about_routine(app: &tauri::AppHandle, vault_path: &str, conversation_id: &str, title: &str, text: &str) {
    crate::chat_engine::post(
        app,
        vault_path,
        crate::models::chat::ChatMessage {
            id: uuid::Uuid::new_v4().to_string(),
            message_type: "system".to_string(),
            subtype: "syn_routine".to_string(),
            timestamp: chrono::Local::now().to_rfc3339(),
            sender: crate::models::chat::ChatSender {
                id: "syn".to_string(),
                name: "Syn".to_string(),
                role: "bot".to_string(),
            },
            content: crate::models::chat::ChatContent {
                title: title.to_string(),
                text: text.to_string(),
                metadata: serde_json::json!({
                    "target_id": conversation_id,
                    "target_type": "syn_conversation",
                }),
            },
            read_receipt: false,
        },
    );

    {
        use tauri_plugin_notification::NotificationExt;
        let body: String = text.lines().next().unwrap_or_default().chars().take(160).collect();
        if let Err(e) = app.notification().builder().title(title).body(body).show() {
            log::warn!("[Syn] Could not show a routine's notification: {e}");
        }
    }
}

// ═══════════════════════════════════════════════════════════════
//  ROUTINES
// ═══════════════════════════════════════════════════════════════

/// A routine as the screen shows it: what it is, and when it runs next.
#[derive(serde::Serialize)]
pub struct RoutineView {
    #[serde(flatten)]
    pub routine: crate::syn::routine::Routine,
    /// `YYYY-MM-DDTHH:MM`, local, or `None` when it is off.
    pub next_run: Option<String>,
    /// The slot it last ran for, when it has.
    pub last_slot: Option<String>,
    /// Whether this computer agreed to run it as it now is. A routine that
    /// arrived by sync, or was changed elsewhere, waits for that. See
    /// `routine::approved_here`.
    pub approved_here: bool,
}

/// Every routine, with when each will next run.
#[tauri::command]
pub async fn syn_list_routines(vault_path: String) -> Result<Vec<RoutineView>, AppError> {
    let book = crate::syn::routine::load(&vault_path);
    crate::syn::routine::agree_to_what_ran_before(&vault_path, &book);
    let now = chrono::Local::now().naive_local();
    Ok(book
        .routines
        .iter()
        .map(|r| RoutineView {
            next_run: crate::syn::routine::next_run(r, now),
            last_slot: book.last_slot.get(&r.id).cloned(),
            approved_here: crate::syn::routine::approved_here(&vault_path, r),
            routine: r.clone(),
        })
        .collect())
}

/// Create a routine, or change one, from the screen.
///
/// A routine is the person deciding what Syn does while they are not looking.
/// Syn may *write* one from a conversation (`routine::draft`), switched off;
/// only the person turns it on — here, or on the card under the answer
/// (`syn_answer_routine_proposal`).
///
/// A new one is not run for a slot that has already passed today: made at
/// 9:00 with a time of 7:30, it waits for tomorrow rather than running the
/// moment it is saved, which would be a surprise.
#[tauri::command]
pub async fn syn_save_routine(
    vault_path: String,
    routine: crate::syn::routine::Routine,
) -> Result<crate::syn::routine::Routine, AppError> {
    crate::syn::routine::check(&routine).map_err(AppError::General)?;
    let mut book = crate::syn::routine::load(&vault_path);
    let mut routine = routine;
    if routine.id.trim().is_empty() {
        routine.id = uuid::Uuid::new_v4().to_string();
    }
    let now = chrono::Local::now().naive_local();
    match book.routines.iter_mut().find(|r| r.id == routine.id) {
        Some(kept) => {
            // Where its runs go is the app's to keep, not the form's.
            routine.conversation_id = kept.conversation_id.clone();
            *kept = routine.clone();
        }
        None => {
            if book.routines.len() >= crate::syn::routine::MOST_ROUTINES {
                return Err(AppError::General(format!(
                    "At most {} routines.",
                    crate::syn::routine::MOST_ROUTINES
                )));
            }
            if let Some(passed) = crate::syn::routine::due(&routine, None, now) {
                book.last_slot.insert(routine.id.clone(), passed);
            }
            book.routines.push(routine.clone());
        }
    }
    crate::syn::routine::save(&vault_path, &book)?;
    // Saved from this computer's screen: this computer agrees to it.
    crate::syn::routine::approve_here(&vault_path, &routine)?;
    Ok(routine)
}

/// Every question Syn is still waiting on an answer to, newest per
/// conversation. Each is shaped like the `syn-consent-needed` or
/// `syn-choice-needed` event that asked it, so the screen reads both the same
/// way. See `run::waiting_questions`.
#[tauri::command]
pub async fn syn_waiting(vault_path: String) -> Result<Vec<serde_json::Value>, AppError> {
    Ok(crate::syn::run::waiting_questions(&vault_path))
}

/// Routines Syn wrote that are waiting for the person, each with the
/// conversation it was proposed in. See `routine::draft`.
#[tauri::command]
pub async fn syn_waiting_routine_proposals(vault_path: String) -> Result<Vec<crate::syn::routine::Routine>, AppError> {
    Ok(crate::syn::routine::proposals(&crate::syn::routine::load(&vault_path)))
}

/// Turn on a routine Syn wrote — and agree to it on this computer — or let it
/// go. See `routine::answer_proposal`.
#[tauri::command]
pub async fn syn_answer_routine_proposal(vault_path: String, routine_id: String, keep: bool) -> Result<(), AppError> {
    crate::syn::routine::answer_proposal(&vault_path, &routine_id, keep, chrono::Local::now().naive_local())
        .map_err(AppError::General)
}

/// Agree, on this computer, to run a routine that was written or changed on
/// another. See `routine::approved_here`.
#[tauri::command]
pub async fn syn_approve_routine(vault_path: String, routine_id: String) -> Result<(), AppError> {
    let book = crate::syn::routine::load(&vault_path);
    let routine = book
        .routines
        .iter()
        .find(|r| r.id == routine_id)
        .ok_or_else(|| AppError::General("No such routine.".into()))?;
    crate::syn::routine::check(routine).map_err(AppError::General)?;
    crate::syn::routine::approve_here(&vault_path, routine)
}

/// Remove a routine. Its conversation stays: what it said is the person's.
#[tauri::command]
pub async fn syn_delete_routine(vault_path: String, routine_id: String) -> Result<(), AppError> {
    let mut book = crate::syn::routine::load(&vault_path);
    book.routines.retain(|r| r.id != routine_id);
    book.last_slot.remove(&routine_id);
    crate::syn::routine::save(&vault_path, &book)
}

/// Run a routine now, to see what it does. Does not count as its scheduled
/// run. Returns straight away; the result arrives where every run's does.
#[tauri::command]
pub async fn syn_run_routine_now(
    app: tauri::AppHandle,
    vault_path: String,
    routine_id: String,
) -> Result<(), AppError> {
    let book = crate::syn::routine::load(&vault_path);
    let routine = book
        .routines
        .into_iter()
        .find(|r| r.id == routine_id)
        .ok_or_else(|| AppError::General("No such routine.".into()))?;
    // Pressed on this computer, with the routine on the screen in front of
    // them: that is agreeing to it. What it may not do is start over a run
    // already going.
    crate::syn::routine::check(&routine).map_err(AppError::General)?;
    if !crate::syn::routine::approved_here(&vault_path, &routine) {
        return Err(AppError::General(
            "This routine was written or changed on another device. Agree to it here first.".into(),
        ));
    }
    if !crate::chat_engine::claim_routine(&routine.id) {
        return Err(AppError::General("This routine is already running.".into()));
    }
    tauri::async_runtime::spawn(async move {
        let id = routine.id.clone();
        if let Err(e) = run_routine(&app, &vault_path, routine, None).await {
            log::error!("[Syn] A routine could not run: {e}");
        }
        crate::chat_engine::release_routine(&id);
    });
    Ok(())
}

/// Write a suggested skill into the vault, turned off.
///
/// Off, and it is the whole safeguard. An agent that enables its own skills is
/// an agent changing its behaviour without anybody knowing, which is what the
/// roadmap's N2 forbids — so this writes a file the user can read, edit and
/// switch on, and nothing else happens until they do.
///
/// `author: syn` so the screen can say where it came from, and `version: 1` so
/// the first edit somebody makes is a version they can roll back from.
fn write_suggested_skill<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    vault_path: &str,
    draft: &crate::syn::reflect::SkillDraft,
    chain: &[String],
    source_run: Option<&str>,
    recipe: Option<&crate::syn::recipe::Recipe>,
    conversation_id: Option<&str>,
) -> Result<Option<String>, AppError> {
    use tauri::Manager;
    let state = app.state::<crate::db::DbState>();
    let ctx = crate::syn::tools::ToolContext {
        db: &state,
        vault_path,
        app,
        run_id: None,
        model: None,
    };

    // The same calls both times, with what differed made a parameter: a
    // recipe, which runs the same way every time and costs no rounds. Prose
    // when the job picked values out of what it found. See
    // `drafting::recipe_from_run`.
    let tier = if recipe.is_some() { crate::syn::skill::Tier::Recipe } else { crate::syn::skill::Tier::Prose };
    let content = crate::syn::drafting::body(&crate::syn::drafting::Draft {
        name: draft.name.clone(),
        description: draft.description.clone(),
        when_to_use: draft.when_to_use.clone(),
        steps: draft.steps.clone(),
        recipe: recipe.cloned(),
    });
    let mut properties = crate::syn::skill::frontmatter(
        &draft.name,
        &draft.description,
        &draft.when_to_use,
        tier,
        chain,
        "syn",
        false,
        1,
    );
    // The shape it came from, kept on the file so a person reading it can see
    // what Syn actually watched them do.
    if let Some(map) = properties.as_object_mut() {
        map.insert("from_chain".to_string(), serde_json::json!(chain));
        if let Some(run) = source_run {
            // So the trial can ask the same question the skill was invented to
            // answer, rather than a question somebody made up for it.
            map.insert("source_run".to_string(), serde_json::json!(run));
        }
        // Asked about under the answer in this conversation, rather than left
        // in a drawer to be found. See `syn::drafting`.
        if let Some(c) = conversation_id {
            map.insert(crate::syn::drafting::PROPOSED_IN.to_string(), serde_json::json!(c));
        }
    }

    let said = crate::syn::tools::execute_tool(
        &ctx,
        "create_node",
        &serde_json::json!({
            "node_type": crate::syn::skill::SKILL_TYPE,
            "title": draft.name,
            "content": content,
            "properties": properties,
        }),
    )?;
    Ok(serde_json::from_str::<serde_json::Value>(&said)
        .ok()
        .and_then(|v| v.get("id").and_then(|i| i.as_str()).map(str::to_string)))
}

/// Put a proposed revision on the skill, without applying it.
///
/// Frontmatter, not the body. The skill is enabled — that is why it ran and why
/// it went wrong — so writing the new steps in would change behaviour the
/// moment they were written, which is an agent editing its own live procedure
/// while nobody is looking. It waits here until a person has read both.
fn stage_revision<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    vault_path: &str,
    skill_id: &str,
    draft: &crate::syn::reflect::RevisionDraft,
) -> Result<(), AppError> {
    use tauri::Manager;
    let state = app.state::<crate::db::DbState>();
    let ctx = crate::syn::tools::ToolContext {
        db: &state,
        vault_path,
        app,
        run_id: None,
        model: None,
    };
    crate::syn::tools::execute_tool(
        &ctx,
        "update_node",
        &serde_json::json!({
            "node_id": skill_id,
            "properties": {
                "pending_revision": draft.steps,
                "revision_because": draft.because,
            },
        }),
    )?;
    Ok(())
}

/// What is wrong with each recipe, by skill id.
///
/// Checked on the screen rather than at run time. A recipe that only reports
/// its problems when the model reaches for it fails in front of the user, half
/// way through a job, in a place where the explanation is a tool result nobody
/// reads. Here it is a line under the skill, before it is ever switched on.
#[tauri::command]
pub async fn syn_recipe_problems(
    state: tauri::State<'_, crate::db::DbState>,
) -> Result<std::collections::HashMap<String, Vec<String>>, AppError> {
    let skills = {
        let db = state
            .hold();
        crate::syn::skill::all(&db)?
    };

    let known: Vec<String> = crate::syn::tools::get_tool_definitions()
        .into_iter()
        .map(|t| t.function.name)
        .collect();

    let mut found = std::collections::HashMap::new();
    for skill in skills {
        if skill.tier != crate::syn::skill::Tier::Recipe {
            continue;
        }
        let problems = match crate::syn::recipe::parse(&skill.body) {
            Ok(Some(recipe)) => crate::syn::recipe::problems(&recipe, &known),
            Ok(None) => vec![
                "this says it is a recipe but has no ```recipe block".to_string()
            ],
            Err(e) => vec![e],
        };
        if !problems.is_empty() {
            found.insert(skill.id, problems);
        }
    }
    Ok(found)
}

/// Start a skill the user will write.
///
/// The app's job here is a well-formed starting point, not a form. A skill is a
/// Markdown file and the place to write one is wherever they already edit their
/// notes; what they cannot be expected to know is which frontmatter keys mean
/// anything, so the template carries that documentation inside itself.
///
/// Turned off, like everything else that arrives without being read. The
/// difference from one Syn wrote is that this one needs no trial — it is theirs,
/// and they may switch it on the moment it says what they want.
#[tauri::command]
pub async fn syn_create_skill(
    app: tauri::AppHandle,
    vault_path: String,
    name: String,
    state: tauri::State<'_, crate::db::DbState>,
) -> Result<String, AppError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AppError::General("A skill needs a name".to_string()));
    }

    {
        let db = state
            .hold();
        if crate::syn::skill::find(&crate::syn::skill::all(&db)?, name).is_some() {
            return Err(AppError::General(format!(
                "There is already a skill called `{name}`"
            )));
        }
    }

    let ctx = crate::syn::tools::ToolContext {
        db: state.inner(),
        vault_path: &vault_path,
        app: &app,
        run_id: None,
        model: None,
    };
    let out = crate::syn::tools::execute_tool(
        &ctx,
        "create_node",
        &serde_json::json!({
            "node_type": crate::syn::skill::SKILL_TYPE,
            "title": name,
            "content": crate::syn::skill::starter_body(),
            "properties": crate::syn::skill::frontmatter(
                name,
                "",
                "",
                crate::syn::skill::Tier::Prose,
                &[],
                "user",
                false,
                1,
            ),
        }),
    )?;

    let id = serde_json::from_str::<serde_json::Value>(&out)
        .ok()
        .and_then(|v| v.get("id").and_then(|i| i.as_str()).map(str::to_string))
        .unwrap_or_default();
    Ok(id)
}

/// One question, answered with the skill and without it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct SkillTrial {
    pub question: String,
    pub without: String,
    pub with: String,
}

/// Try a skill before turning it on.
///
/// The roadmap's third step, and the one it says may not be skipped. It asks
/// the question the skill was invented to answer — the goal of the run that
/// produced it — twice: once with the vault as it stands, and once with this
/// skill's steps in front of the model.
///
/// The second arm hands the model the body directly rather than waiting for it
/// to call `load_skill`. That is deliberate and worth being clear about: the
/// question here is "if it follows these steps, is the answer better", not
/// "will it choose to". The second question is real and is what
/// `syn_skill_usage` counts, but it is not what somebody deciding whether to
/// trust a procedure needs to know first.
///
/// Recording the trial on the file is what makes step 4 enforceable: until this
/// has run, `Skill::may_be_enabled` says no.
#[tauri::command]
pub async fn syn_skill_trial(
    app: tauri::AppHandle,
    vault_path: String,
    skill_id: String,
    state: tauri::State<'_, crate::db::DbState>,
) -> Result<SkillTrial, AppError> {
    let settings = settings_for(&vault_path);
    // A trial drives a run of its own, so the switch has to reach it as well —
    // otherwise "Syn is off" would still be able to call tools from the skills
    // screen.
    if !settings.enabled {
        return Err(AppError::General(SWITCHED_OFF.to_string()));
    }
    let model = settings
        .default_model
        .clone()
        .ok_or_else(|| AppError::General("No model is configured".to_string()))?;

    let (skill, remembered, index_without) = {
        let db = state
            .hold();
        let skills = crate::syn::skill::all(&db)?;
        let skill = skills
            .iter()
            .find(|s| s.id == skill_id)
            .cloned()
            .ok_or_else(|| AppError::General(format!("No skill at {skill_id}")))?;
        let remembered = crate::syn::memory::all(&db)
            .map(|m| crate::syn::memory::memory_block(&m, crate::syn::memory::MEMORY_BUDGET_CHARS))
            .unwrap_or(None);
        let index = crate::syn::skill::index_block(&skills, crate::syn::skill::INDEX_BUDGET_CHARS);
        (skill, remembered, index)
    };

    // The question the skill exists to answer. Its own `when_to_use` is the
    // fallback, and a poor one — it describes the moment, not the request — but
    // a run can be pruned away and a trial should still be possible.
    let question = skill
        .source_run
        .as_deref()
        .and_then(|id| crate::syn::run::get_run(&vault_path, id).ok())
        .map(|run| run.goal)
        .filter(|goal| !goal.trim().is_empty())
        .unwrap_or_else(|| {
            if skill.when_to_use.trim().is_empty() {
                skill.description.clone()
            } else {
                skill.when_to_use.clone()
            }
        });

    // With the skill: it is named in the index and its steps are in front of
    // the model, as they would be after `load_skill`.
    let mut enabled_for_trial = skill.clone();
    enabled_for_trial.enabled = true;
    let index_with = crate::syn::skill::index_block(
        &[enabled_for_trial],
        crate::syn::skill::INDEX_BUDGET_CHARS,
    )
    .map(|index| {
        format!(
            "{index}\n\n=== THE STEPS OF `{}` ===\n{}\n=== END ===",
            skill.name, skill.body
        )
    });

    let provider = provider_for(&app, &settings).await;
    let ask = |skills: Option<&str>| {
        let standing = standing_instructions(&app, &vault_path, &settings);
        let system = PromptPlan::for_chat(ChatPrompt {
            context: "",
            custom: standing.as_deref(),
            skills,
            memory: remembered.as_deref(), focus: None, thread: None, counted: None, timeline: None,
            budget_chars: DEFAULT_BUDGET_CHARS,
        })
        .render();
        vec![
            crate::syn::provider::ChatMessage::new("system", system),
            crate::syn::provider::ChatMessage::new("user", question.clone()),
        ]
    };

    let mut answers = Vec::new();
    for messages in [ask(index_without.as_deref()), ask(index_with.as_deref())] {
        let reply = provider
            .chat(crate::syn::provider::ChatRequest {
                model: &model,
                messages: &messages,
                temperature: Some(settings.temperature),
                num_ctx: settings.num_ctx,
                tools: None,
                json_schema: None,
            })
            .await
            .map_err(|e| AppError::General(format!("The trial could not run: {e}")))?;
        answers.push(reply.content);
    }

    // Only now, and only because both halves came back: a trial that failed
    // half way should not unlock anything.
    {
        use tauri::Manager;
        let handle = app.clone();
        let db = handle.state::<crate::db::DbState>();
        let ctx = crate::syn::tools::ToolContext {
            db: &db,
            vault_path: &vault_path,
            app: &app,
            run_id: None,
            model: None,
        };
        crate::syn::tools::execute_tool(
            &ctx,
            "update_node",
            &serde_json::json!({
                "node_id": skill.id,
                "properties": { "trial_at": chrono::Utc::now().to_rfc3339()[..10].to_string() },
            }),
        )?;
    }

    Ok(SkillTrial {
        question,
        without: answers[0].clone(),
        with: answers[1].clone(),
    })
}

/// Everything the user has agreed to, or refused, on this device.
/// A page in the browsing window handing back what it is showing.
///
/// # The one command remote content may call
///
/// Everything else in this app is unreachable from a page — a capability's
/// `remote` field defaults to `None`, so `capabilities/*.json` grant local
/// content only, and `browser::the_browsing_window_grants_no_page_any_command`
/// keeps it that way.
///
/// This is the single exception, and it is shaped to be a boring one: it takes
/// a string and returns nothing. It cannot read the vault, touch a file, or
/// reach another command. The string is the page's own HTML, which was always
/// going to be written by a stranger — it goes straight into `web::wrap`, the
/// boundary that already assumes exactly that.
///
/// The nonce is why an advert in an iframe cannot answer first with a page
/// nobody asked for.
#[tauri::command]
pub async fn syn_browser_content(
    waiting: tauri::State<'_, crate::syn::browser::Waiting>,
    nonce: String,
    url: String,
    html: String,
) -> Result<(), AppError> {
    crate::syn::browser::accept(&waiting, &nonce, url, html);
    Ok(())
}

/// Everything Syn can reach, with what each one needs, what undoes it, what it
/// costs, how often it has been used, and whether it is switched on.
///
/// The question the inspector could not answer. It had *what did it do*, *what
/// was it told* and *what has it been allowed* — and no way to find out what it
/// can reach in the first place, which is the question people ask before they
/// decide to trust something rather than after.
///
/// It could not answer the next one either: *and may I change that*. The list
/// was a catalogue with no controls, so the only way to turn anything off was
/// to wait for Syn to ask about it — which, of twenty-nine tools, happened for
/// exactly one.
///
/// The usage tally is a whole-directory read. It costs about a megabyte of
/// JSON on a vault with a few hundred runs, on a panel somebody opened
/// deliberately, and it is what turns twenty-nine decisions into one.
#[tauri::command]
pub async fn syn_list_tools(
    vault_path: String,
) -> Result<Vec<crate::syn::registry::ToolCard>, AppError> {
    let ledger = crate::syn::consent::load(&vault_path);
    let now = chrono::Utc::now().to_rfc3339();
    let used = crate::syn::run::tool_usage(&vault_path);

    Ok(crate::syn::registry::catalogue(&ledger, &now)
        .into_iter()
        .map(|mut card| {
            if let Some((count, last)) = used.get(&card.name) {
                card.used = *count;
                card.last_used = Some(last.clone());
            }
            card
        })
        .collect())
}

/// Turn a whole kind of power on or off.
///
/// # Why the switch is a `Never` and not a setting of its own
///
/// Because the ledger already answers "what may Syn do", the Permissions tab
/// already shows it, and `decide` already reads it before anything runs. A
/// second list of enabled tools would be the same fact written twice, and two
/// places to edit one contract is how the two come to disagree — which this
/// codebase has watched happen often enough to have a rule about it.
///
/// So switching off records the same `Never` a person would have produced by
/// answering a card, and switching back on is the same revoke the Permissions
/// tab already offers. One record, two views of it.
///
/// The capability arrives from the screen as the value it was given, rather
/// than as a key the front end assembles. A scope string composed in
/// TypeScript would be a second copy of `scope_key`, and the first thing it
/// would do is drift.
#[tauri::command]
pub async fn syn_set_capability(
    vault_path: String,
    capability: crate::syn::consent::Capability,
    allowed: bool,
) -> Result<(), AppError> {
    if allowed {
        let Some(scope) = capability.scope_key() else {
            // Nothing to take back: `Spend` and `Execute` are asked every time
            // and no answer to them is kept. Silence rather than an error,
            // because "it is already on" is what the caller wanted.
            return Ok(());
        };
        return crate::syn::consent::revoke(&vault_path, &scope);
    }

    crate::syn::consent::record(
        &vault_path,
        &capability,
        crate::syn::consent::Answer::Never,
        chrono::Utc::now(),
    )
}

#[tauri::command]
pub async fn syn_list_grants(vault_path: String) -> Result<Vec<crate::syn::consent::Grant>, AppError> {
    Ok(crate::syn::consent::load(&vault_path).grants)
}

/// Take one of those back.
#[tauri::command]
pub async fn syn_revoke_grant(vault_path: String, scope: String) -> Result<(), AppError> {
    crate::syn::consent::revoke(&vault_path, &scope)
}

/// What Syn has done that reached past the vault.
#[tauri::command]
pub async fn syn_audit_log(vault_path: String) -> Result<Vec<crate::syn::audit::Entry>, AppError> {
    Ok(crate::syn::audit::read(&vault_path))
}

/// Say which one was meant.
///
/// Records the pick and puts the question away. It does **not** carry on with
/// the work — the same reasoning as `syn_answer_consent`: the person is in a
/// conversation, the natural way to say *go on* is to say it, and work
/// restarting behind them while they are still reading why it stopped is the
/// thing a card in the transcript exists to avoid.
///
/// What the screen does instead is put the answer in the composer, so saying
/// *go on* is one keystroke. See `syn::ambiguity`.
#[tauri::command]
pub async fn syn_answer_choice(
    vault_path: String,
    run_id: String,
    node_id: String,
) -> Result<bool, AppError> {
    let mut run = crate::syn::run::get_run(&vault_path, &run_id)?;
    // A question the conversation has gone on past is not answered: the run
    // carrying on would act on what it read back then. See `run::superseded`.
    if crate::syn::run::superseded(&vault_path, &run) {
        return Ok(false);
    }
    let Some(choice) = run.pending_choice.clone() else {
        // Already answered, or answered in another window. Not an error.
        return Ok(false);
    };

    // Written into the transcript, not only cleared. "Syn stopped, and the
    // user said this one" is the whole record of a decision somebody made, and
    // a run that quietly resumed with no trace of being asked would be a run
    // nobody can audit.
    let named = choice
        .candidates
        .iter()
        .find(|c| c.id == node_id)
        .map(|c| c.title.clone())
        .unwrap_or_else(|| node_id.clone());
    run.note(
        run.spent.iterations,
        format!("Asked which of {}; the user said \"{named}\".", choice.candidates.len()),
    );

    run.pending_choice = None;
    crate::syn::run::save_run(&vault_path, &run)?;
    Ok(true)
}

/// Answer the question a run stopped on.
///
/// Records the answer, clears the question, and says whether there was one —
/// `false` means it had already been answered, here or in another window.
///
/// # Why the answer has to travel
///
/// The run that asked has stopped for good; the work carries on as a new run.
/// So `Always` reaches it through the ledger, `Never` reaches it through the
/// ledger, and `Once` — which the ledger deliberately does not record — would
/// reach nothing at all. It was, until this, a button that changed nothing:
/// the card went away, no permission was granted, and the next attempt asked
/// the identical question.
///
/// `consent::allow_once` holds it in memory instead, keyed to this
/// conversation and spent the first time it is used.
///
/// # And why answering carries on
///
/// The earlier shape stopped here and left it to the user to say *go on*, so
/// that work would not restart while somebody was still reading why it
/// stopped. That reasoning is right about `syn_answer_choice`, where the answer
/// is a fact the next message has to carry. It is wrong here. Pressing **Just
/// this once** *is* saying go on, and asking somebody to then say it again in
/// words is asking the same question twice — which is what it felt like: a
/// question, an answer, and silence.
///
/// The carrying-on is the caller's, not this command's: it holds the stream and
/// the conversation. See `MessagesApp`.
#[tauri::command]
pub async fn syn_answer_consent(
    vault_path: String,
    run_id: String,
    answer: crate::syn::consent::Answer,
) -> Result<bool, AppError> {
    answer_consent(vault_path, run_id, answer, false).await
}

/// `syn_answer_consent`, and the yes to a command on this Mac, which only
/// `syn_confirm_command` gives — `in_the_dialog` says the person said it in the
/// system's own dialog, which nothing on the page can press (A22).
pub(crate) async fn answer_consent(
    vault_path: String,
    run_id: String,
    answer: crate::syn::consent::Answer,
    in_the_dialog: bool,
) -> Result<bool, AppError> {
    let mut run = crate::syn::run::get_run(&vault_path, &run_id)?;
    // A question the conversation has gone on past is not answered: the run
    // carrying on would act on what it read back then. See `run::superseded`.
    if crate::syn::run::superseded(&vault_path, &run) {
        return Ok(false);
    }
    let Some(ask) = run.pending_consent.clone() else {
        // Already answered, or answered in another window. Not an error.
        return Ok(false);
    };

    // "Always" where the card did not offer it is "this time": a send whose
    // arguments are free is not remembered. See `declared::write_may_be_remembered`.
    let answer = if answer == crate::syn::consent::Answer::Always && !ask.can_be_remembered {
        crate::syn::consent::Answer::Once
    } else {
        answer
    };
    // Not now and this session are answers about one call, and only a card
    // about one call offers them; to any other they are "this time" and "no".
    let answer = match answer {
        crate::syn::consent::Answer::Session if !ask.per_call => crate::syn::consent::Answer::Once,
        crate::syn::consent::Answer::NotNow if !ask.per_call => crate::syn::consent::Answer::Never,
        a => a,
    };
    // A command on this Mac: a yes is to one run, and is said in the system's
    // dialog. From the page only no is taken.
    let one_run = ask.capability == crate::syn::consent::Capability::Execute;
    let answer = match answer {
        crate::syn::consent::Answer::Session | crate::syn::consent::Answer::Always if one_run => crate::syn::consent::Answer::Once,
        a => a,
    };
    if one_run && answer == crate::syn::consent::Answer::Once && !in_the_dialog {
        return Err(AppError::General(
            "a command on this Mac is confirmed in the system's dialog: syn_confirm_command".into(),
        ));
    }
    crate::syn::consent::record(&vault_path, &ask.capability, answer, chrono::Utc::now())?;
    if let Some(conversation_id) = run.conversation_id.as_deref() {
        let call = run.pending_call.as_ref();
        match answer {
            crate::syn::consent::Answer::Once if one_run => {
                if let Some(call) = call {
                    crate::syn::consent::grant_one_run(conversation_id, &call.function.name, &call.function.arguments);
                }
            }
            crate::syn::consent::Answer::Once => {
                crate::syn::consent::allow_until_done(conversation_id, &ask.capability);
                // And the call itself, which is what counts once the conversation
                // has read something untrusted. See `consent::allow_call_until_done`.
                if let Some(call) = call {
                    crate::syn::consent::allow_call_until_done(conversation_id, &call.function.name, &call.function.arguments);
                }
            }
            crate::syn::consent::Answer::Session => {
                if let Some(call) = call {
                    crate::syn::consent::allow_call_in_session(conversation_id, &call.function.name, &call.function.arguments);
                }
            }
            crate::syn::consent::Answer::NotNow => {
                if let Some(call) = call {
                    crate::syn::consent::decline_call_until_done(conversation_id, &call.function.name, &call.function.arguments);
                }
            }
            _ => {}
        }
    }
    crate::syn::audit::record_best_effort(
        &vault_path,
        &run_id,
        &ask.tool,
        &ask.capability,
        match answer {
            crate::syn::consent::Answer::Never | crate::syn::consent::Answer::NotNow => crate::syn::audit::Outcome::Refused,
            _ => crate::syn::audit::Outcome::Allowed,
        },
        run.surface,
    );

    // Written into the transcript, not only cleared — the same reason as
    // `syn_answer_choice`. A run that was stopped, answered and carried on with
    // no record of being asked is a run nobody can audit afterwards.
    run.note(
        run.spent.iterations,
        format!(
            "Asked permission to {}; the user said {}.",
            ask.about,
            match answer {
                crate::syn::consent::Answer::Once if one_run => "yes to one run, in the system's dialog",
                crate::syn::consent::Answer::Once => "just this once",
                crate::syn::consent::Answer::Always => "always",
                crate::syn::consent::Answer::Never => "never",
                crate::syn::consent::Answer::NotNow => "not now, to this call",
                crate::syn::consent::Answer::Session => "yes to this call for the rest of the conversation",
            }
        ),
    );

    run.pending_consent = None;
    crate::syn::run::save_run(&vault_path, &run)?;
    Ok(true)
}

/// The person's answer to a plan of sends: the requests they approve, by hash.
/// Every other request is declined; one Rust flagged cannot be approved.
/// Returns whether there was a plan to answer. See `syn::writes`.
#[tauri::command]
pub async fn syn_answer_writes(vault_path: String, run_id: String, approved: Vec<String>) -> Result<bool, AppError> {
    let mut run = crate::syn::run::get_run(&vault_path, &run_id)?;
    // A question the conversation has gone on past is not answered: the run
    // carrying on would act on what it read back then. See `run::superseded`.
    if crate::syn::run::superseded(&vault_path, &run) {
        return Ok(false);
    }
    let Some(plan) = run.writes.as_mut() else { return Ok(false) };
    if !plan.awaiting() {
        return Ok(false);
    }
    let mut yes = 0;
    let mut no = 0;
    for r in plan.requests.iter_mut().filter(|r| r.state == crate::syn::writes::State::Proposed) {
        if r.problems.is_empty() && approved.contains(&r.hash) {
            r.state = crate::syn::writes::State::Approved;
            yes += 1;
        } else {
            r.state = crate::syn::writes::State::Declined;
            no += 1;
        }
    }
    // On the record, as consent is: which sends the person let go.
    for r in plan.requests.iter().filter(|r| r.state == crate::syn::writes::State::Approved) {
        crate::syn::audit::record_best_effort(
            &vault_path,
            &run_id,
            &r.tool,
            &crate::syn::consent::Capability::NetWrite { domain: r.connector.clone(), tool: r.operation.clone() },
            crate::syn::audit::Outcome::Allowed,
            run.surface,
        );
    }
    run.note(run.spent.iterations, format!("The user approved {yes} of the planned sends and declined {no}."));
    crate::syn::run::save_run(&vault_path, &run)?;
    Ok(true)
}

/// Changes waiting on a card, for every run that ended with some held: what
/// the card shows on opening, when the event that put it there was missed.
/// See `syn::changes`.
#[tauri::command]
pub async fn syn_waiting_changes(vault_path: String) -> Result<Vec<serde_json::Value>, AppError> {
    let mut runs = crate::syn::run::load_all(&vault_path)?;
    runs.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    Ok(runs
        .into_iter()
        .filter(|r| r.parent_run_id.is_none() && r.state == crate::syn::run::RunState::Done)
        .filter_map(|r| {
            let set = r.changes.filter(|c| c.awaiting())?;
            Some(serde_json::json!({ "run_id": r.id, "conversation_id": r.conversation_id, "changes": set }))
        })
        .collect())
}

/// The person's answer to the changes a run held: the ones they approve, by
/// hash, are made now; the rest are let go. Returns where each ended up.
/// See `syn::changes`.
#[tauri::command]
pub async fn syn_answer_changes(
    app: tauri::AppHandle,
    vault_path: String,
    run_id: String,
    approved: Vec<String>,
    state: tauri::State<'_, crate::db::DbState>,
) -> Result<Vec<crate::syn::changes::Outcome>, AppError> {
    answer_changes(&app, state.inner(), &vault_path, &run_id, &approved)
}

pub(crate) fn answer_changes<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    db: &crate::db::DbState,
    vault_path: &str,
    run_id: &str,
    approved: &[String],
) -> Result<Vec<crate::syn::changes::Outcome>, AppError> {
    let mut run = crate::syn::run::get_run(vault_path, run_id)?;
    let Some(mut set) = run.changes.take().filter(|c| c.awaiting()) else {
        return Ok(Vec::new());
    };
    let outcomes = crate::syn::changes::apply(app, db, vault_path, run_id, &mut set, approved);
    let count = |s: crate::syn::changes::State| outcomes.iter().filter(|o| o.state == s).count();
    run.note(
        run.spent.iterations,
        format!(
            "The user approved {} of the held changes ({} made, {} could not be) and let {} go.",
            approved.len(),
            count(crate::syn::changes::State::Applied),
            count(crate::syn::changes::State::Failed),
            count(crate::syn::changes::State::Declined),
        ),
    );
    run.changes = Some(set);
    crate::syn::run::save_run(vault_path, &run)?;
    Ok(outcomes)
}

/// Skills Syn wrote that are waiting for the person, each with the
/// conversation it was proposed in. See `syn::drafting`.
#[tauri::command]
pub async fn syn_waiting_skill_proposals(
    state: tauri::State<'_, crate::db::DbState>,
) -> Result<Vec<crate::syn::drafting::Proposal>, AppError> {
    let db = state.hold();
    Ok(crate::syn::drafting::waiting(&db))
}

/// Keep a skill Syn wrote — switched on, from now — or let it go to the trash.
/// See `syn::drafting`.
#[tauri::command]
pub async fn syn_answer_skill_proposal(
    app: tauri::AppHandle,
    vault_path: String,
    skill_id: String,
    keep: bool,
    state: tauri::State<'_, crate::db::DbState>,
) -> Result<(), AppError> {
    crate::syn::drafting::answer(&app, state.inner(), &vault_path, &skill_id, keep).map_err(AppError::General)
}

/// The person's answer to a connector Syn drafted and proposed. Approving is
/// done on the card itself, with `syn_instance_approve`, before this; this
/// only says the person answered, so the run can carry on. Returns whether a
/// connector was waiting. See `connector::authoring`.
#[tauri::command]
pub async fn syn_answer_connector(vault_path: String, run_id: String, approved: bool) -> Result<bool, AppError> {
    let mut run = crate::syn::run::get_run(&vault_path, &run_id)?;
    // A question the conversation has gone on past is not answered: the run
    // carrying on would act on what it read back then. See `run::superseded`.
    if crate::syn::run::superseded(&vault_path, &run) {
        return Ok(false);
    }
    let Some(id) = run.pending_connector.clone() else { return Ok(false) };
    if run.state != crate::syn::run::RunState::AwaitingApproval {
        return Ok(false);
    }
    if !approved {
        run.declined_connector = Some(id.clone());
    }
    run.note(
        run.spent.iterations,
        format!("The user {} the connector `{id}`.", if approved { "answered on" } else { "declined" }),
    );
    crate::syn::run::save_run(&vault_path, &run)?;
    Ok(true)
}

/// Transactions Syn staged, waiting for the person in Finance. See `syn::staging`.
#[tauri::command]
pub async fn syn_staged_list(vault_path: String) -> Result<Vec<crate::syn::staging::Staged>, AppError> {
    Ok(crate::syn::staging::list(&vault_path))
}

/// A staging's rows, as the CSV Finance's import preview reads.
#[tauri::command]
pub async fn syn_staged_text(vault_path: String, id: String) -> Result<String, AppError> {
    crate::syn::staging::text_of(&vault_path, &id).map_err(AppError::General)
}

/// Imported, or set aside by the person.
#[tauri::command]
pub async fn syn_staged_discard(vault_path: String, id: String) -> Result<(), AppError> {
    crate::syn::staging::discard(&vault_path, &id).map_err(AppError::General)
}

/// Open a page for the person — beside the conversation, or in their browser.
///
/// The one door for *following a link*: a source chip under an answer, a link
/// inside an answer, a link in a note. They all look the same to whoever clicks
/// them, so they had better behave the same.
///
/// # Why the fallback lives here and not on the screen
///
/// Because there are two reasons the pane can say no and they deserve opposite
/// answers, and only this side knows which one happened.
///
/// **There is no room, or no pane on this platform.** A phone has no
/// `add_child` at all, and a window narrower than a conversation plus a browser
/// gets no pane by design. Neither is a decision about the *address*, so the
/// page goes to the browser the person already has. That is a layout answer.
///
/// **The address is refused.** `guard` is what keeps this app from being talked
/// into fetching `127.0.0.1` and the rest of the local network, and a link in
/// an answer is written by a model reading pages off the internet. Handing a
/// refused address to the browser holding every cookie the person owns would be
/// worse than the thing the guard was written to stop — so a refusal is a
/// refusal, and it is not quietly redirected.
///
/// A screen with its own fallback could not tell those apart, and would have
/// turned the second into the first.
#[tauri::command]
pub async fn syn_open_page(app: tauri::AppHandle, url: String) -> Result<f64, AppError> {
    crate::syn::browser::guard(&url)?;

    #[cfg(desktop)]
    {
        use tauri::Manager;
        let nonce = uuid::Uuid::new_v4().to_string();
        {
            let waiting = app.state::<crate::syn::browser::Waiting>();
            let mut pending: std::sync::MutexGuard<'_, crate::syn::browser::Pending> =
                waiting.lock().unwrap_or_else(|e| e.into_inner());
            pending.nonce = nonce.clone();
            pending.reply = None;
            pending.loaded = false;
        }
        // They clicked it, so the pane is theirs: it stays until they close it,
        // and the end of a run does not take it away.
        crate::syn::pane::opened_by_the_person(true);

        match crate::syn::pane::open(&app, &url, &nonce) {
            Ok(share) => return Ok(share),
            Err(e) => log::info!("[Syn] No pane for {url} ({e}); handing it to the browser"),
        }
    }

    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(&url, None::<&str>)
        .map_err(|e| AppError::General(format!("Could not open {url}: {e}")))?;
    Ok(0.0)
}

/// Follow a link in the person's own browser, whatever the pane could do.
///
/// For "Open links in: your computer's browser", the default. The same guard
/// as `syn_open_page` comes first, for the same reason: a link in an answer is
/// written by a model reading the internet, and the browser it would land in
/// holds every cookie the person has — so an address on this machine or its
/// network is refused here too, not handed over.
#[tauri::command]
pub async fn open_link_in_system_browser(app: tauri::AppHandle, url: String) -> Result<(), AppError> {
    crate::syn::browser::guard(&url)?;
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(&url, None::<&str>)
        .map_err(|e| AppError::General(format!("Could not open {url}: {e}")))
}

/// Open the browsing pane on a page, inside the main window.
///
/// Called from the globe in the left rail and from the address bar above the
/// pane. Syn does not come through here — `browser::visit` calls `pane::open`
/// directly, because the two openings differ in exactly one thing and it
/// matters: **whose the pane is**. Pressed the globe and it is the person's, so
/// it stays until they close it; opened to look something up and it belongs to
/// the run. See `pane::syn_may_close_it`.
///
/// The question this was originally written to answer — does the layout hold
/// when the window is resized — was answered, and not the way it was asked.
/// The app's own webview cannot be moved on macOS at all: `set_bounds` returns
/// `Ok` and does nothing. The app draws itself narrower instead, and only the
/// pane is placed. See `syn::pane`.
#[tauri::command]
pub async fn syn_pane_open(app: tauri::AppHandle, url: String) -> Result<f64, AppError> {
    #[cfg(desktop)]
    {
        // A nonce per opening, exactly as `browser::visit` does: without one an
        // advert in an iframe could answer first and hand Syn a page nobody
        // asked for.
        use tauri::Manager;
        let nonce = uuid::Uuid::new_v4().to_string();
        {
            let waiting = app.state::<crate::syn::browser::Waiting>();
            let mut pending: std::sync::MutexGuard<'_, crate::syn::browser::Pending> =
                waiting.lock().unwrap_or_else(|e| e.into_inner());
            pending.nonce = nonce.clone();
            pending.reply = None;
            pending.loaded = false;
        }
        // The fraction of the window the pane takes. The app draws itself
        // narrower by exactly that much — see `syn::pane` for why the app's own
        // webview is not moved instead.
        // Pressed the globe, so it is theirs: it stays until they close it, and
        // the end of a run does not take it away. See `pane::syn_may_close_it`.
        crate::syn::pane::opened_by_the_person(true);
        crate::syn::pane::open(&app, &url, &nonce)
    }
    #[cfg(mobile)]
    {
        let _ = (app, url);
        Err(AppError::General(
            "The browsing pane is a desktop thing; `add_child` does not exist on mobile".into(),
        ))
    }
}

/// Drag the edge between the conversation and the browsing pane.
///
/// Takes the share the pointer is asking for and returns what the window could
/// actually give — the floors live in `syn::pane::layout`, so the screen never
/// has to hold a second copy of them.
#[tauri::command]
pub async fn syn_pane_resize(app: tauri::AppHandle, share: f64) -> Result<f64, AppError> {
    #[cfg(desktop)]
    {
        crate::syn::pane::drag_to(&app, share)
    }
    #[cfg(mobile)]
    {
        let _ = (app, share);
        Ok(0.0)
    }
}

/// Say how much of the app's width is furniture rather than conversation.
///
/// The icon rail, plus whichever mini-app sidebar is showing, plus nothing
/// else. `pane::layout` adds what a conversation needs and clamps the edge
/// against the sum.
///
/// # Why this crosses at all
///
/// Because the floor was measuring the app's whole webview and calling it the
/// conversation. Inside that webview sit sixty-four pixels of rail and a thread
/// list somebody can pull anywhere between 240 and 560, so a floor of 320 left
/// the conversation with less than nothing — and the pane could be dragged
/// clean over it, all the way to the sidebar.
///
/// How wide that furniture is right now is a fact only the screen has. The
/// policy stays in `pane`: this carries the fact to it, and does not carry an
/// opinion.
///
/// Re-arranging afterwards is the point rather than a side effect: a sidebar
/// pulled wider while the pane is open has to push the pane, or the two overlap
/// again by a different route.
#[tauri::command]
pub async fn syn_pane_room(app: tauri::AppHandle, chrome: u32) -> Result<f64, AppError> {
    crate::syn::pane::the_app_needs_room_for(chrome);

    #[cfg(desktop)]
    {
        Ok(crate::syn::pane::rearrange(&app))
    }
    #[cfg(mobile)]
    {
        let _ = app;
        Ok(0.0)
    }
}

/// What the browsing pane is showing, for the address bar to draw.
///
/// Asked once when the app starts, because the pane outlives a reload of the
/// front end: everything after that arrives as `syn-pane-page`. Without this
/// the bar would come back blank beside a pane still showing a page.
#[tauri::command]
pub async fn syn_pane_page(
    app: tauri::AppHandle,
) -> Result<Option<crate::syn::pane::Showing>, AppError> {
    Ok(crate::syn::pane::showing(&app))
}

/// The way back, and the way forward again.
///
/// `history.back()` in the page rather than a runtime call, because there is no
/// runtime call: neither Tauri nor wry exposes a webview's history. It is the
/// same thing a browser's own button does, and the navigation it causes goes
/// through `may_go_to` like every other.
#[tauri::command]
pub async fn syn_pane_back(app: tauri::AppHandle) -> Result<(), AppError> {
    step_history(&app, "back")
}

/// Forward again, having gone back.
#[tauri::command]
pub async fn syn_pane_forward(app: tauri::AppHandle) -> Result<(), AppError> {
    step_history(&app, "forward")
}

/// One step through the pane's history, in either direction.
///
/// `direction` is never user text — the two commands above pass a literal — so
/// there is nothing here for a page to steer. Written as one function anyway,
/// because two copies of an `eval` differing by one word is how the wrong word
/// gets into one of them.
fn step_history(app: &tauri::AppHandle, direction: &str) -> Result<(), AppError> {
    #[cfg(desktop)]
    {
        use tauri::Manager;
        let pane = app
            .get_webview(crate::syn::pane::PANE)
            .ok_or_else(|| AppError::General("There is no browsing pane".into()))?;
        pane.eval(format!("history.{direction}()"))
            .map_err(|e| AppError::General(format!("Could not go {direction}: {e}")))
    }
    #[cfg(mobile)]
    {
        let _ = (app, direction);
        Ok(())
    }
}

/// Put the browsing pane away and give the app its window back.
#[tauri::command]
pub async fn syn_pane_close(app: tauri::AppHandle) -> Result<(), AppError> {
    #[cfg(desktop)]
    {
        crate::syn::pane::close(&app)
    }
    #[cfg(mobile)]
    {
        let _ = app;
        Ok(())
    }
}

/// Signal the engine to stop the current generation.
#[tauri::command]
pub async fn syn_stop_generation(conversation_id: Option<String>) -> Result<(), AppError> {
    SynEngine::stop_generation(conversation_id.as_deref());
    Ok(())
}

/// Stop one run by its own id.
///
/// The chat presses stop on a conversation and knows nothing about runs; the
/// runs panel presses stop on the run in front of it.
#[tauri::command]
pub async fn syn_cancel_run(run_id: String) -> Result<(), AppError> {
    crate::syn::engine::stop_run(&run_id);
    Ok(())
}

// ═══════════════════════════════════════════════════════════════
//  RUNS
// ═══════════════════════════════════════════════════════════════

/// Every run in the vault, newest first.
///
/// `is_live` is handed in so a run left `Working` by a process that has since
/// ended is reported as interrupted rather than as still going.
#[tauri::command]
pub async fn syn_list_runs(vault_path: String) -> Result<Vec<RunSummary>, AppError> {
    crate::syn::run::list_runs(&vault_path, crate::syn::engine::is_live)
}

/// One run in full, including every step.
#[tauri::command]
pub async fn syn_get_run(vault_path: String, run_id: String) -> Result<Run, AppError> {
    crate::syn::run::get_run(&vault_path, &run_id)
}

/// What a step actually returned, when its preview was not the whole of it.
///
/// `None` for the ordinary step, whose preview *is* the whole of it — the panel
/// then shows what it already has and offers nothing to expand.
///
/// # Why this is a command and not a bigger run file
///
/// `list_runs` parses every run in the directory, which is why there is a
/// retention cap at all. A page read of twenty-four thousand characters in each
/// of five steps would make opening the list slow, always, for the sake of
/// something almost nobody opens — so the whole results live in
/// `runs/results/{id}.json` and are fetched one at a time.
#[tauri::command]
pub async fn syn_run_result(
    vault_path: String,
    run_id: String,
    step: u32,
) -> Result<Option<String>, AppError> {
    crate::syn::run::load_result(&vault_path, &run_id, step)
}

#[tauri::command]
pub async fn syn_delete_run(vault_path: String, run_id: String) -> Result<(), AppError> {
    crate::syn::run::delete_run(&vault_path, &run_id)
}

// ═══════════════════════════════════════════════════════════════
//  MEMORY
// ═══════════════════════════════════════════════════════════════

/// Everything Syn remembers, most recently confirmed first.
///
/// One typed command rather than letting the screen read raw nodes: a memory
/// has a dozen frontmatter keys with defaults and clamping, and a screen that
/// re-derived those would be a second opinion about what a memory is — the
/// sort that agrees until it does not. Editing goes the other way, through the
/// ordinary node write path, because a memory is an ordinary node and that
/// path already has versions, sync and a trash behind it.
/// Every skill in the vault, enabled or not.
///
/// Both, unlike the index the model is given. The screen is where a person
/// turns one on, and they cannot turn on something they cannot see.
///
/// Each as this device may use it: one switched on in its file but not yet
/// allowed here says `waiting_here`, and the screen offers to allow it.
#[tauri::command]
pub async fn syn_list_skills(
    vault_path: String,
    state: tauri::State<'_, crate::db::DbState>,
) -> Result<Vec<crate::syn::skill::Skill>, AppError> {
    let db = state
        .hold();
    crate::syn::skill::all_here(&db, &vault_path)
}

/// Allow a skill on this device, as it now is: after the person turned it on,
/// saved it or took a revision on the Skills screen here, or pressed "Use on
/// this device" for one that changed elsewhere. See `skill::all_here`.
#[tauri::command]
pub async fn syn_skill_approve_here(
    vault_path: String,
    skill_id: String,
    state: tauri::State<'_, crate::db::DbState>,
) -> Result<(), AppError> {
    let db = state
        .hold();
    let skill = crate::syn::skill::all(&db)?
        .into_iter()
        .find(|s| s.id == skill_id)
        .ok_or_else(|| AppError::General(format!("No skill at {skill_id}")))?;
    crate::syn::skill::approve_here(&vault_path, &skill)
}

/// Which skills have actually been opened, and when.
///
/// The one number that says whether any of this works. A skill can be enabled,
/// indexed, well written and never once reached for, and nothing else in the
/// app would say so — the model deciding to skip it is a decision with no
/// trace. Memory spent weeks in exactly that state.
#[tauri::command]
pub async fn syn_skill_usage(
    vault_path: String,
) -> Result<Vec<crate::syn::skill::Usage>, AppError> {
    let runs = crate::syn::run::load_all(&vault_path)?;
    Ok(crate::syn::skill::usage(&runs))
}

#[tauri::command]
pub async fn syn_list_memories(
    state: tauri::State<'_, crate::db::DbState>,
) -> Result<Vec<crate::syn::memory::Memory>, AppError> {
    let db = state
        .hold();
    crate::syn::memory::all(&db)
}

/// What the pinned memories cost, against what they are allowed.
///
/// Shown on the memory screen so that pinning is visibly a budget rather than
/// a checkbox: a user who pins their twentieth memory should be able to see
/// that the earlier ones are being dropped before it happens to them.
#[derive(serde::Serialize)]
pub struct MemoryBudget {
    /// Everything remembered. All of it rides in the prompt until the budget
    /// bites, so this — not `pinned` — is what the user is looking at when they
    /// ask what Syn is working from.
    pub total: usize,
    /// How many of those are pinned, which now decides only who survives a cut.
    pub pinned: usize,
    pub chars: usize,
    pub budget_chars: usize,
    /// Memories that do not fit and are being left out of the prompt.
    pub dropped: usize,
}

#[tauri::command]
pub async fn syn_memory_budget(
    state: tauri::State<'_, crate::db::DbState>,
) -> Result<MemoryBudget, AppError> {
    let memories = {
        let db = state
            .hold();
        crate::syn::memory::all(&db)?
    };
    let total = memories.len();
    let pinned = memories.iter().filter(|m| m.pinned).count();
    let block = crate::syn::memory::memory_block(
        &memories,
        crate::syn::memory::MEMORY_BUDGET_CHARS,
    );
    let chars = block.as_deref().map(|b| b.chars().count()).unwrap_or(0);
    // Counted by the module that renders the lines. Counting `- [` here was
    // wrong the moment instructions stopped carrying a `[kind]` label, and it
    // was wrong quietly: the number just drifted.
    let shown = block
        .as_deref()
        .map(crate::syn::memory::lines_shown)
        .unwrap_or(0);

    Ok(MemoryBudget {
        total,
        pinned,
        chars,
        budget_chars: crate::syn::memory::MEMORY_BUDGET_CHARS,
        dropped: total.saturating_sub(shown),
    })
}

/// What Syn would like to remember, waiting to be allowed to.
#[tauri::command]
pub async fn syn_list_proposals(
    vault_path: String,
) -> Result<Vec<crate::syn::proposal::Proposal>, AppError> {
    Ok(crate::syn::proposal::list(&vault_path))
}

/// Accept one: write the memory, and take it out of the tray.
///
/// The memory is written through the same tool the assistant calls, so a
/// memory the user approved and one Syn was told directly are the same kind of
/// thing on disk — same provenance fields, same folder, same history.
#[tauri::command]
pub async fn syn_accept_proposal(
    app: tauri::AppHandle,
    vault_path: String,
    proposal_id: String,
    state: tauri::State<'_, crate::db::DbState>,
) -> Result<(), AppError> {
    let Some(p) = crate::syn::proposal::take(&vault_path, &proposal_id)? else {
        // Already gone — a second click, or two windows. Not an error.
        return Ok(());
    };

    // A proposal may say it replaces something. The reflector names the entry
    // by its text, because text is what it was shown; the id is resolved here,
    // where the memories actually are.
    //
    // As written first, then folded: a reflector that quoted the sentence
    // without a tone mark still means that sentence, and a whole sentence
    // differing only by marks is not a different memory in any vault.
    let replaced = p.supersedes.as_deref().and_then(|body| {
        let wanted = body.trim().to_lowercase();
        let db = state.lock().ok()?;
        let all = crate::syn::memory::all(&db).ok()?;
        all.iter()
            .find(|m| m.body.trim().to_lowercase() == wanted)
            .or_else(|| all.iter().find(|m| crate::search_fold::same_folded(&m.body, body)))
            .map(|m| m.id.clone())
    });

    let ctx = crate::syn::tools::ToolContext {
        db: state.inner(),
        vault_path: &vault_path,
        app: &app,
        run_id: Some(&p.source_run),
        model: None,
    };
    crate::syn::tools::execute_tool(
        &ctx,
        "remember",
        &serde_json::json!({
            "body": p.body,
            "kind": p.kind,
            "subject": p.subject,
            "confidence": p.confidence,
            // Explicit, whatever the proposing run's question said. A memory
            // Syn proposed and the user merely agreed to should not outrank
            // one the user asked for by name when the budget has to choose.
            // No `review_after`: `remember` gives it the kind's default, the
            // same as a memory the model wrote directly.
            "pinned": false,
            "supersedes": replaced,
        }),
    )?;

    // Retire the old one only after the new one is written, and by trashing it
    // rather than deleting it: the user accepted a replacement, not a loss, and
    // `restore_node` is the way back if the replacement turns out to be wrong.
    if let Some(old) = replaced {
        if let Err(e) = crate::syn::tools::execute_tool(
            &ctx,
            "trash_node",
            &serde_json::json!({ "node_id": old }),
        ) {
            // The new memory is already saved. Failing the whole accept here
            // would leave the user unable to accept anything, so this reports
            // and moves on: two memories that disagree is a worse prompt, not a
            // broken one.
            log::warn!("[Syn] Superseded memory {old} could not be retired: {e}");
        }
    }
    Ok(())
}

/// Decline one. Nothing is written, and nothing is left behind.
#[tauri::command]
pub async fn syn_dismiss_proposal(
    vault_path: String,
    proposal_id: String,
) -> Result<(), AppError> {
    // Taking it out of the queue is not enough. Reflection runs after every
    // message and is free to suggest the same thing again; without a record of
    // the refusal it will, and the user declines it a second time.
    crate::syn::proposal::dismiss(&vault_path, &proposal_id)?;
    Ok(())
}

// ═══════════════════════════════════════════════════════════════
//  WHAT SYN IS ACTUALLY TOLD
// ═══════════════════════════════════════════════════════════════

/// The system prompt this vault would send, and where its room goes.
///
/// `message` is optional: with one, retrieval runs and the preview includes the
/// context that question would pull in, which is the only way to see how much
/// of the window retrieval is taking. Without one, it is the fixed part.
///
/// `focus` is the screen to preview against, and the panel passes what the user
/// is actually looking at. Without it, the one screen that says what Syn is told
/// would be the one screen where the on-screen section is invisible — which is
/// the failure this command exists to prevent.
#[tauri::command]
pub async fn syn_preview_prompt(
    app: tauri::AppHandle,
    vault_path: String,
    message: Option<String>,
    focus: Option<crate::syn::focus::Focus>,
    state: tauri::State<'_, crate::db::DbState>,
) -> Result<PromptPreview, AppError> {
    let settings = settings_for(&vault_path);

    // The preview has to show the memory and skill sections too, or the one
    // screen that says what Syn is told would be the one place they are not
    // visible.
    let (remembered, skill_index) = {
        let db = state
            .hold();
        (
            crate::syn::memory::all(&db)
                .map(|m| {
                    crate::syn::memory::memory_block(&m, crate::syn::memory::MEMORY_BUDGET_CHARS)
                })
                .unwrap_or(None),
            crate::syn::skill::all_here(&db, &vault_path)
                .map(|s| {
                    crate::syn::skill::index_block(&s, crate::syn::skill::INDEX_BUDGET_CHARS)
                })
                .unwrap_or(None),
        )
    };

    let context = match message.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
        Some(message) if settings.rag_enabled => {
            let config = RagConfig {
                enabled: true,
                max_context_chars: settings.max_context_chars,
                include_finance: settings.include_finance,
                include_feeds: settings.include_feeds,
                graph_expansion_depth: settings.graph_expansion_depth,
            };
            let db = state
                .hold();
            let retrieved = rag::retrieve_context(&db, message, &[], &config)?;
            rag::format_context(&retrieved)
        }
        _ => String::new(),
    };

    let standing = standing_instructions(&app, &vault_path, &settings);
    let mut preview: PromptPreview = PromptPlan::for_chat(ChatPrompt {
        context: &context,
        custom: standing.as_deref(),
        skills: skill_index.as_deref(),
        memory: remembered.as_deref(),
        focus: focus.as_ref(), thread: None, counted: None, timeline: None,
        budget_chars: DEFAULT_BUDGET_CHARS,
    })
    .into();
    preview.provider = settings.provider;
    Ok(preview)
}

// ═══════════════════════════════════════════════════════════════
//  THREADS — the work that is open between the two of them
// ═══════════════════════════════════════════════════════════════
//
// Three commands and no tools. A thread is an ordinary node, so `query_nodes`,
// `get_node` and `update_node` already reach it and adding tools that repeat
// them would cost tokens on every turn of every conversation for nothing.
//
// What is *not* ordinary is starting one, and that is deliberately a person's
// job rather than the model's. A tool the model has to think of calling is a
// tool that does not get called — `recall` went unused across fifteen real
// runs. So: a button calls this, and from then on the thread reaches the model
// by riding in the prompt. See `syn/thread.rs`.

/// Every thread in the vault, most recently moved first.
#[tauri::command]
pub async fn syn_list_threads(
    state: tauri::State<'_, crate::db::DbState>,
) -> Result<Vec<crate::syn::thread::Thread>, AppError> {
    let db = state
        .hold();
    crate::syn::thread::all(&db)
}

/// Start a thread, and answer with the node it became.
///
/// The body is the three questions work always has rather than an empty file,
/// because an empty document is one nobody writes in and both of them are meant
/// to.
#[tauri::command]
pub async fn syn_open_thread(
    app: tauri::AppHandle,
    vault_path: String,
    title: String,
    state: tauri::State<'_, crate::db::DbState>,
) -> Result<String, AppError> {
    let title = title.trim();
    if title.is_empty() {
        return Err(AppError::General("A thread needs a name".into()));
    }

    // Through `execute_tool` rather than a write of its own. That is the path
    // every node Syn creates already takes — free path, frontmatter, index,
    // and the `node:created` event the open windows listen for — and a second
    // implementation of it is a second thing to keep correct.
    let ctx = crate::syn::tools::ToolContext {
        db: state.inner(),
        vault_path: &vault_path,
        app: &app,
        run_id: None,
        model: None,
    };

    let result = crate::syn::tools::execute_tool(
        &ctx,
        "create_node",
        &serde_json::json!({
            "node_type": crate::syn::thread::THREAD_TYPE,
            "title": title,
            "content": crate::syn::thread::starting_body(),
            "properties": crate::syn::thread::frontmatter(
                crate::syn::thread::State::Mine,
                None,
            ),
        }),
    )?;

    created_id(&result).ok_or_else(|| AppError::General(format!("The thread was not created: {result}")))
}

/// The id `create_node` answers with.
///
/// It says `id`. This read `node_id`, the name the *other* node tools take
/// their argument by, so every thread was written to the vault and then
/// reported as not created — and pressing again made `… (1).md`.
fn created_id(result: &str) -> Option<String> {
    let v = serde_json::from_str::<serde_json::Value>(result).ok()?;
    v.get("id").or_else(|| v.get("node_id")).and_then(|id| id.as_str()).map(str::to_string)
}

/// Move a thread: whose turn it is, and what it is waiting for.
///
/// A command rather than leaving it to `update_node`, because `state` is the
/// one field with a closed set of values and the one a typo turns into
/// `resting` silently. Everything else about a thread is edited as the node it
/// is.
#[tauri::command]
pub async fn syn_move_thread(
    app: tauri::AppHandle,
    vault_path: String,
    id: String,
    thread_state: String,
    waiting_for: Option<String>,
    state: tauri::State<'_, crate::db::DbState>,
) -> Result<(), AppError> {
    let parsed = crate::syn::thread::State::parse(&thread_state);
    if parsed.as_str() != thread_state.trim().to_lowercase() {
        return Err(AppError::General(format!(
            "`{thread_state}` is not a state a thread has"
        )));
    }

    let ctx = crate::syn::tools::ToolContext {
        db: state.inner(),
        vault_path: &vault_path,
        app: &app,
        run_id: None,
        model: None,
    };
    crate::syn::tools::execute_tool(
        &ctx,
        "update_node",
        &serde_json::json!({
            "node_id": id,
            "properties": crate::syn::thread::frontmatter(parsed, waiting_for.as_deref()),
        }),
    )?;
    Ok(())
}

/// How often Syn was standing on something, across the runs still on disk.
///
/// The one number `syn::footing` exists to produce. Collected since Nhát 5 and
/// shown by nothing — which is the fourth time this codebase has measured
/// something and left it where nobody would see it. See `footing::Tally`.
#[tauri::command]
pub async fn syn_footing_tally(
    vault_path: String,
) -> Result<crate::syn::footing::Tally, AppError> {
    let runs = crate::syn::run::load_all(&vault_path)?;
    Ok(crate::syn::footing::tally(&runs))
}

/// How often what Syn has actually fires: rounds, endings, ceilings, the
/// tools that are Syn's own machinery, memory and skills in the prompt,
/// tokens by day. See `syn::stats`.
///
/// Read from the runs on this device and returned to the screen that asked.
/// Nothing is written and nothing is sent anywhere.
///
/// A run on disk that says `Working` while nothing drives it is counted as
/// interrupted, the way `list_runs` would show it — but only here, in memory.
/// `load_all` is read-only on purpose, and a screen of numbers has no business
/// repairing files on its way past.
#[tauri::command]
pub async fn syn_stats(vault_path: String) -> Result<crate::syn::stats::Stats, AppError> {
    let mut runs = crate::syn::run::load_all(&vault_path)?;
    for run in &mut runs {
        if run.state == crate::syn::run::RunState::Working && !crate::syn::engine::is_live(&run.id) {
            run.state = crate::syn::run::RunState::Interrupted;
        }
    }
    Ok(crate::syn::stats::stats(&runs, chrono::Local::now()))
}

/// How often a thread was in front of Syn, and how often it wrote back.
///
/// Read off the run transcripts, which already record every tool call. Nothing
/// new is written to say this — the one field added was `Run::thread`, because
/// the prompt that carried the thread is rebuilt each turn and kept nowhere.
#[tauri::command]
pub async fn syn_thread_usage(
    vault_path: String,
) -> Result<crate::syn::thread::Stats, AppError> {
    Ok(crate::syn::thread::usage(&crate::syn::run::load_all(&vault_path)?))
}

/// What the user has told Syn to always do, as they wrote it.
///
/// The whole file, not the part that fits the prompt: somebody editing their
/// own instructions should see all of them. `syn::instructions::block` is what
/// decides how much is sent, and it says so when it cuts.
#[tauri::command]
pub async fn syn_get_instructions(vault_path: String) -> Result<String, AppError> {
    let settings = settings_for(&vault_path);
    if let Some(from_settings) = settings.custom_system_prompt.as_deref() {
        crate::syn::instructions::migrate(&vault_path, from_settings);
    }
    Ok(crate::syn::instructions::load(&vault_path)
        .or(settings.custom_system_prompt)
        .unwrap_or_default())
}

/// Write them. An empty body removes the file.
///
/// The setting is cleared at the same time, so that what is on screen and what
/// reaches the model cannot come from two places.
#[tauri::command]
pub async fn syn_save_instructions(vault_path: String, body: String) -> Result<(), AppError> {
    crate::syn::instructions::save(&vault_path, &body)
        .map_err(|e| AppError::General(format!("Could not write {}: {e}", crate::syn::instructions::FILE)))?;

    let mut settings = settings_for(&vault_path);
    if settings.custom_system_prompt.is_some() {
        settings.custom_system_prompt = None;
        crate::syn::settings::save_settings(&vault_path, &settings)?;
    }
    Ok(())
}

/// The four-question draft, for the editor to offer on an empty file.
///
/// A command rather than a copy of the text in TypeScript, for the reason every
/// other shared literal in this app is read across the boundary rather than
/// duplicated: two copies of a contract drift, and the half the user reads
/// would not be the half Syn is held to.
///
/// It only hands the text over. Nothing here writes it — the file appears when
/// the user saves, and until then they have agreed to nothing.
#[tauri::command]
pub async fn syn_instructions_template() -> Result<String, AppError> {
    Ok(crate::syn::instructions::TEMPLATE.to_string())
}

/// Where the file is, so the interface can say it.
#[tauri::command]
pub async fn syn_instructions_path(vault_path: String) -> Result<String, AppError> {
    Ok(crate::syn::instructions::path(&vault_path)
        .to_string_lossy()
        .to_string())
}

// ═══════════════════════════════════════════════════════════════
//  CONVERSATION CRUD
// ═══════════════════════════════════════════════════════════════

/// List all conversations in the vault (metadata only, sorted by recency).
#[tauri::command]
pub async fn syn_list_conversations(vault_path: String) -> Result<Vec<SynConversation>, AppError> {
    conversation::list_conversations(&vault_path)
}

/// Load a full conversation by ID (metadata + all messages).
#[tauri::command]
pub async fn syn_get_conversation(
    vault_path: String,
    conversation_id: String,
) -> Result<SynConversationFull, AppError> {
    conversation::get_conversation(&vault_path, &conversation_id)
}

/// Create a new empty conversation.
#[tauri::command]
pub async fn syn_create_conversation(
    vault_path: String,
    title: Option<String>,
) -> Result<SynConversation, AppError> {
    conversation::create_conversation(&vault_path, title)
}

/// Move a conversation, and the runs it made, to the Trash.
#[tauri::command]
pub async fn syn_delete_conversation(
    vault_path: String,
    conversation_id: String,
) -> Result<(), AppError> {
    // Into the Trash like any other delete, with its runs beside it: the
    // words, and everything its turns read, leave `Syn/` — and so stop
    // syncing — but come back with Restore for 30 days.
    let landed = crate::commands::trash::trash_conversation(&vault_path, &conversation_id)?;
    log::info!("[Syn] Moved conversation {conversation_id} to {landed}");
    Ok(())
}

/// Rename a conversation.
#[tauri::command]
pub async fn syn_rename_conversation(
    vault_path: String,
    conversation_id: String,
    title: String,
) -> Result<(), AppError> {
    conversation::rename_conversation(&vault_path, &conversation_id, &title)
}

/// Export a conversation as markdown.
#[tauri::command]
pub async fn syn_export_conversation(
    vault_path: String,
    conversation_id: String,
) -> Result<String, AppError> {
    conversation::export_conversation_markdown(&vault_path, &conversation_id)
}


#[cfg(test)]
mod send_steps {
    //! The steps of `send_message_inner` that decide something without the
    //! app, the network or the disk — which is most of what can go wrong in it.
    use super::*;

    fn said(id: &str, role: &str, content: &str) -> SynMessage {
        serde_json::from_value(serde_json::json!({
            "id": id, "role": role, "content": content, "timestamp": "2026-09-26T00:00:00Z",
        }))
        .expect("a message")
    }

    fn conversation(provider: Option<&str>, model: Option<&str>, messages: Vec<SynMessage>) -> SynConversationFull {
        SynConversationFull {
            meta: serde_json::from_value(serde_json::json!({
                "id": "c1", "title": "", "model": model, "provider": provider,
                "message_count": messages.len(), "created_at": "", "updated_at": "", "pinned": false,
            }))
            .expect("meta"),
            messages,
        }
    }

    fn request(message: &str) -> SynChatRequest {
        serde_json::from_value(serde_json::json!({ "conversation_id": "c1", "message": message }))
            .expect("a request")
    }

    #[test]
    fn a_model_pinned_under_another_provider_is_not_sent_to_this_one() {
        let settings = SynSettings { provider: SynProvider::Gemini, default_model: Some("gemini-3-flash".into()), ..Default::default() };
        let pinned_elsewhere = conversation(Some("ollama"), Some("gemma4:e4b"), vec![]);
        assert_eq!(choose_model(&request("x"), &pinned_elsewhere, &settings, crate::syn::surface::Surface::App), "gemini-3-flash");

        let pinned_here = conversation(Some("gemini"), Some("gemini-3-pro"), vec![]);
        assert_eq!(choose_model(&request("x"), &pinned_here, &settings, crate::syn::surface::Surface::App), "gemini-3-pro");

        let mut asked = request("x");
        asked.model = Some("gemini-2.5-flash".into());
        assert_eq!(choose_model(&asked, &pinned_here, &settings, crate::syn::surface::Surface::App), "gemini-2.5-flash", "what this send asked for wins");
    }

    /// The phone answers with the default, whatever the conversation last used.
    #[test]
    fn telegram_answers_with_the_default() {
        let settings = SynSettings { provider: SynProvider::OpenAiCompat, default_model: Some("gpt-6-luna".into()), ..Default::default() };
        let telegram = conversation(Some("open_ai_compat"), Some("gpt-5.6-luna"), vec![]);
        assert_eq!(choose_model(&request("x"), &telegram, &settings, crate::syn::surface::Surface::Telegram), "gpt-6-luna");
        assert_eq!(choose_model(&request("x"), &telegram, &settings, crate::syn::surface::Surface::App), "gpt-5.6-luna", "the app keeps its pin");
    }

    #[test]
    fn a_new_question_goes_into_the_conversation() {
        let mut conv = conversation(None, None, vec![]);
        let turn = open_turn(&mut conv, &request("Minh ở đâu?")).expect("a turn");
        assert_eq!(turn.question, "Minh ở đâu?");
        assert_eq!(conv.messages.len(), 1);
        assert!(turn.asked.is_some() && turn.placeholder.is_none());
    }

    /// Carrying on after permission asks the same question again; it is not a
    /// new, empty one, and the empty bubble the stop left is taken out.
    #[test]
    fn carrying_on_reuses_the_question_and_drops_the_empty_answer() {
        let mut conv = conversation(None, None, vec![said("u1", "user", "đọc genk.vn"), said("a1", "assistant", "")]);
        let mut carrying_on = request("");
        carrying_on.resume_run = Some("run-1".into());
        let turn = open_turn(&mut conv, &carrying_on).expect("a turn");
        assert_eq!(turn.question, "đọc genk.vn");
        assert_eq!(turn.placeholder.as_deref(), Some("a1"));
        assert!(turn.asked.is_none());
        assert_eq!(conv.messages.len(), 1);
    }

    /// Answering "which one" carries on with the person's words as a new turn,
    /// and the empty bubble the stop left goes.
    #[test]
    fn carrying_on_with_words_is_a_new_turn() {
        let mut conv = conversation(None, None, vec![said("u1", "user", "xoá note hợp đồng"), said("a1", "assistant", "")]);
        let mut chose = request("Cái \"Hợp đồng VPB\".");
        chose.resume_run = Some("run-1".into());
        let turn = open_turn(&mut conv, &chose).expect("a turn");
        assert_eq!(turn.question, "Cái \"Hợp đồng VPB\".");
        assert_eq!(turn.placeholder.as_deref(), Some("a1"));
        assert!(turn.asked.is_some());
        let contents: Vec<&str> = conv.messages.iter().map(|m| m.content.as_str()).collect();
        assert_eq!(contents, vec!["xoá note hợp đồng", "Cái \"Hợp đồng VPB\"."]);
    }

    #[test]
    fn carrying_on_with_nothing_asked_is_refused() {
        let mut conv = conversation(None, None, vec![]);
        let mut carrying_on = request("");
        carrying_on.resume_run = Some("run-1".into());
        assert!(open_turn(&mut conv, &carrying_on).is_err());
    }

    /// Regenerate: the old exchange, and anything after it, goes before the
    /// question goes in again.
    #[test]
    fn asking_again_replaces_the_exchange_it_names() {
        let mut conv = conversation(
            None,
            None,
            vec![said("u1", "user", "a"), said("a1", "assistant", "b"), said("u2", "user", "c"), said("a2", "assistant", "d")],
        );
        let mut again = request("c");
        again.replacing = Some("a2".into());
        open_turn(&mut conv, &again).expect("a turn");
        let contents: Vec<&str> = conv.messages.iter().map(|m| m.content.as_str()).collect();
        assert_eq!(contents, vec!["a", "b", "c"]);

        let mut unknown = request("e");
        unknown.replacing = Some("nowhere".into());
        open_turn(&mut conv, &unknown).expect("a turn");
        assert_eq!(conv.messages.len(), 4, "an id that is not an answer here is ignored");
    }

    fn retrieved() -> crate::models::syn::RetrievalResult {
        serde_json::from_value(serde_json::json!({
            "context_chunks": [],
            "total_tokens_estimate": 0,
            "sources": [{ "id": "Notes/a.md", "title": "A", "node_type": "note" }],
        }))
        .expect("retrieval")
    }

    /// A stop for permission is not an answer: no sources pinned under an
    /// empty bubble, and no footing tallied for words never said.
    #[test]
    fn nothing_is_settled_on_an_answer_that_was_not_given() {
        let mut run = Run::new("q", Some("c-settle-1".into()), Budget::from_settings(&SynSettings::default()));
        let mut empty = said("a1", "assistant", "");
        settle(&mut run, &mut empty, retrieved(), "c-settle-1");
        assert!(empty.sources.is_none() && empty.footing.is_none() && run.footing.is_none());
    }

    #[test]
    fn an_answer_without_tools_stands_on_what_was_retrieved() {
        let mut run = Run::new("q", Some("c-settle-2".into()), Budget::from_settings(&SynSettings::default()));
        let mut answer = said("a1", "assistant", "Đây là câu trả lời.");
        settle(&mut run, &mut answer, retrieved(), "c-settle-2");
        assert_eq!(answer.sources.as_ref().map(Vec::len), Some(1));
        assert!(answer.footing.is_some());
        assert_eq!(run.footing, answer.footing);
        assert_eq!(run.retrieved.as_deref(), Some(&["Notes/a.md".to_string()][..]));
    }

    fn three_retrieved() -> crate::models::syn::RetrievalResult {
        serde_json::from_value(serde_json::json!({
            "context_chunks": [],
            "total_tokens_estimate": 0,
            "sources": [
                { "id": "Notes/a.md", "title": "A", "node_type": "note" },
                { "id": "Notes/b.md", "title": "B", "node_type": "note" },
                { "id": "Notes/c.md", "title": "C", "node_type": "note" },
            ],
        }))
        .expect("retrieval")
    }

    fn ids(message: &SynMessage) -> Vec<&str> {
        message.sources.iter().flatten().map(|s| s.id.as_str()).collect()
    }

    /// The source an answer cites leads, and `[3]` in the text still opens C.
    #[test]
    fn a_cited_source_stands_first_and_its_number_follows_it() {
        let mut run = Run::new("q", Some("c-settle-3".into()), Budget::from_settings(&SynSettings::default()));
        let mut answer = said("a1", "assistant", "Giá theo ghế [3]. Mai phản đối [3][1].");
        settle(&mut run, &mut answer, three_retrieved(), "c-settle-3");

        assert_eq!(ids(&answer), vec!["Notes/c.md", "Notes/a.md", "Notes/b.md"]);
        assert_eq!(answer.content, "Giá theo ghế [1]. Mai phản đối [1][2].");
    }

    /// With tools, retrieval is left off — except what the answer cited, which
    /// goes before the pages the tools read.
    #[test]
    fn with_tools_only_a_cited_retrieved_source_is_kept() {
        let mut run = Run::new("q", Some("c-settle-4".into()), Budget::from_settings(&SynSettings::default()));
        let mut answer = said("a1", "assistant", "Theo ghi chú [2].");
        answer.tool_calls_log = Some(vec![serde_json::from_value(serde_json::json!({
            "conversation_id": "c-settle-4", "tool_name": "browse", "tool_args": {}, "result_preview": "", "iteration": 1,
        }))
        .expect("a tool call")]);
        answer.sources = Some(vec![crate::models::syn::SourceRef {
            id: "https://a.test/".into(),
            title: "A page".into(),
            node_type: "web".into(),
        }]);
        settle(&mut run, &mut answer, three_retrieved(), "c-settle-4");

        assert_eq!(ids(&answer), vec!["Notes/b.md", "https://a.test/"]);
        assert_eq!(answer.content, "Theo ghi chú [1].");

        let mut uncited = said("a2", "assistant", "Không trích gì.");
        uncited.tool_calls_log = answer.tool_calls_log.clone();
        settle(&mut run, &mut uncited, three_retrieved(), "c-settle-4");
        assert!(uncited.sources.is_none(), "nothing retrieved stands under an answer that used tools and cited none");
    }

    /// `[7]` under three sources is flagged under the answer and on the run.
    /// The sentence it follows stays.
    #[test]
    fn a_citation_to_a_source_that_was_never_given_is_flagged() {
        let mut run = Run::new("q", Some("c-settle-5".into()), Budget::from_settings(&SynSettings::default()));
        let mut answer = said("a1", "assistant", "Đúng [1]. Có lẽ đúng [7].");
        settle(&mut run, &mut answer, three_retrieved(), "c-settle-5");

        assert!(answer.content.starts_with("Đúng [1]. Có lẽ đúng [7]."), "{}", answer.content);
        assert!(answer.content.contains("[7] above points to no source"), "{}", answer.content);
        assert!(
            run.steps.iter().any(|s| s.preview.contains("[7]")),
            "the run records it too"
        );
    }

    /// R1: "only this time" to a read, in a run writing a plan, is not approval
    /// of the plan. The run carrying on writes the plan still.
    #[test]
    fn carrying_on_keeps_a_plan_a_plan() {
        let mut stopped = Run::new("lên kế hoạch dọn note", Some("c1".into()), Budget::from_settings(&SynSettings::default()));
        stopped.plan_only = true;
        stopped.read_untrusted = true;
        stopped.plan = crate::syn::run::plan_from(&serde_json::json!({
            "steps": [{ "text": "xoá note cũ", "status": "todo" }],
        }))
        .expect("a plan");
        stopped.destinations.note_seen_in("https://news.example/a");
        stopped.tool_groups = vec!["history".into()];

        let mut run = Run::new("lên kế hoạch dọn note", Some("c1".into()), Budget::from_settings(&SynSettings::default()));
        carry_over(&mut run, &stopped);

        assert!(run.plan_only);
        assert!(run.read_untrusted);
        assert_eq!(run.plan.len(), 1);
        assert!(run.destinations.may_visit("https://news.example/a"));
        assert_eq!(run.tool_groups, vec!["history".to_string()]);
        assert_eq!(run.resumed_from.as_deref(), Some(stopped.id.as_str()));
    }

    /// What the round asked for after the stopping call, and what the run held
    /// for the person, both go on with the run that carries it on.
    #[test]
    fn carrying_on_keeps_the_rest_of_the_round_and_the_held_changes() {
        let call = |id: &str| crate::models::syn::ToolCall {
            id: Some(id.into()),
            function: crate::models::syn::ToolCallFunction { name: "list_trash".into(), arguments: serde_json::json!({}) },
            thought_signature: None,
        };
        let mut stopped = Run::new("x", Some("c1".into()), Budget::from_settings(&SynSettings::default()));
        stopped.pending_call = Some(call("c1"));
        stopped.pending_rest = vec![call("c2")];
        stopped.changes = Some(crate::syn::changes::Changeset::default());
        let mut run = Run::new("x", Some("c1".into()), Budget::from_settings(&SynSettings::default()));
        carry_over(&mut run, &stopped);
        assert_eq!(run.pending_rest.len(), 1);
        assert!(run.changes.is_some());

        // A run that stopped on a question of *which* has no call to make:
        // nothing of its round is replayed.
        stopped.pending_call = None;
        let mut run = Run::new("x", Some("c1".into()), Budget::from_settings(&SynSettings::default()));
        carry_over(&mut run, &stopped);
        assert!(run.pending_rest.is_empty());
    }

    fn chunk(id: &str, source_type: &str, title: &str) -> crate::models::syn::ContextChunk {
        crate::models::syn::ContextChunk {
            source_id: id.into(),
            source_type: source_type.into(),
            title: title.into(),
            content: String::new(),
            relevance_score: 1.0,
            metadata: None,
        }
    }

    #[test]
    fn retrieved_feed_and_file_text_are_somebody_elses_words() {
        let db = crate::db::DbBridge::new_in_memory_full().expect("db");
        db.store_file_text("Files/hop-dong.md", &["Điều 4. Bên B thanh toán".to_string()]).expect("text");

        assert!(retrieved_untrusted(&db, &[chunk("Feeds/a.md", "feed_article", "Tin")]));
        assert!(retrieved_untrusted(&db, &[chunk("Files/hop-dong.md", "file", "hop-dong.pdf")]));
        assert!(!retrieved_untrusted(&db, &[chunk("Notes/a.md", "note", "A"), chunk("x", "finance", "Tháng 9")]));
    }

    /// A clipped page retrieved into the prompt is the page's words, by its
    /// web `source`; the user's own note beside it is not.
    #[test]
    fn a_retrieved_clipping_is_somebody_elses_words() {
        let db = crate::db::DbBridge::new_in_memory_full().expect("db");
        for (id, properties) in [
            ("Clippings/vendor.md", serde_json::json!({ "source": "https://vendor.example/onboarding" })),
            ("Notes/mine.md", serde_json::json!({ "source": { "node": "Notes/uat.md" } })),
        ] {
            db.upsert_node(&crate::models::node::NodeMetadata {
                id: id.into(),
                node_type: "note".into(),
                title: id.into(),
                content: String::new(),
                properties,
                created_at: "2026-01-01 00:00:00".into(),
                updated_at: "2026-01-01 00:00:00".into(),
                timestamp: 0,
                blocks: None,
            })
            .expect("seed");
        }
        assert!(retrieved_untrusted(&db, &[chunk("Clippings/vendor.md", "note", "Vendor")]));
        assert!(!retrieved_untrusted(&db, &[chunk("Notes/mine.md", "note", "Mine")]));
    }

    /// The Telegram turn this was found by: a photo, then "lưu vào file daily
    /// hôm nay". Retrieval brought back photos sent from the phone months
    /// earlier — the word "photo" is in their names — and the daily note was
    /// refused `update_node`, in this message and in every one after it.
    #[test]
    fn a_photo_with_no_words_in_it_is_not_somebody_elses_words() {
        let db = crate::db::DbBridge::new_in_memory_full().expect("db");
        let photos = [
            chunk("Files/213c.md", "file", "1777869634-photo_2026-05-04_11-39-51.jpg"),
            chunk("Files/852d.md", "file", "1777869634-photo_2026-05-04_11-39-46.jpg"),
        ];
        assert!(!retrieved_untrusted(&db, &photos));

        // A caption that read the words in a screenshot is words all the same.
        db.store_file_text("Files/852d.md", &["Ảnh chụp tin nhắn: chuyển khoản ngay".to_string()]).expect("text");
        assert!(retrieved_untrusted(&db, &photos));
    }

    /// A22: a script in the page can press the card's buttons. A yes to a
    /// command on this Mac comes only from the system's dialog, and is a yes
    /// to one run; from the page, only no is taken.
    #[tokio::test]
    async fn a_command_is_said_yes_to_in_the_systems_dialog_and_only_there() {
        use crate::syn::consent::{Answer, Ask, Capability};
        let dir = tempfile::tempdir().expect("vault");
        let vault = dir.path().to_string_lossy().to_string();
        let line = serde_json::json!({ "command": "git push", "cwd": "~/code/synabit" });
        let waiting = |conversation: &str| {
            let mut run = Run::new("đẩy code lên", Some(conversation.into()), Budget::from_settings(&SynSettings::default()));
            let mut ask = Ask::about("machine_host", &Capability::Execute, "2026-11-05T00:00:00Z");
            ask.per_call = true;
            run.pending_consent = Some(ask);
            run.pending_call = Some(crate::models::syn::ToolCall {
                id: Some("c1".into()),
                function: crate::models::syn::ToolCallFunction { name: "machine_host".into(), arguments: line.clone() },
                thought_signature: None,
            });
            crate::syn::run::save_run(&vault, &run).expect("saved");
            run.id
        };

        for answer in [Answer::Once, Answer::Session, Answer::Always] {
            let run = waiting("conv-host-page");
            assert!(syn_answer_consent(vault.clone(), run.clone(), answer).await.is_err(), "{answer:?} from the page");
            assert!(!crate::syn::consent::has_one_run("conv-host-page", "machine_host", &line));
            assert!(crate::syn::run::get_run(&vault, &run).expect("run").pending_consent.is_some(), "still asking");
        }
        let run = waiting("conv-host-page");
        assert!(syn_answer_consent(vault.clone(), run, Answer::NotNow).await.expect("no is taken"));
        assert!(crate::syn::consent::call_declined("conv-host-page", "machine_host", &line));

        let run = waiting("conv-host-dialog");
        assert!(answer_consent(vault.clone(), run, Answer::Once, true).await.expect("answered"));
        assert!(crate::syn::consent::has_one_run("conv-host-dialog", "machine_host", &line));
        assert!(!crate::syn::consent::allowed_until_done("conv-host-dialog", &Capability::Execute), "not the scope");
        assert!(!crate::syn::consent::call_allowed_until_done("conv-host-dialog", "machine_host", &line), "not the work");
    }

    /// A thread made is a thread reported made.
    #[test]
    fn a_created_thread_is_read_back_by_the_id_create_node_gives() {
        let said = r#"{"success":true,"id":"SynThreads/This week in Rust.md","type":"syn_thread","title":"This week in Rust","message":"Created syn_thread 'This week in Rust'"}"#;
        assert_eq!(created_id(said).as_deref(), Some("SynThreads/This week in Rust.md"));
        assert_eq!(created_id(r#"{"error":"nope"}"#), None);
    }
}

#[cfg(test)]
mod family_safe_settings {
    use super::*;

    /// Saving settings is not a way round the PIN, in either direction.
    #[test]
    fn saving_settings_never_changes_what_the_file_says_about_family_safe() {
        let dir = tempfile::tempdir().expect("vault");
        let vault = dir.path().to_str().expect("utf8");

        let on = SynSettings { family_safe: true, ..Default::default() };
        crate::syn::settings::save_settings(vault, &on).expect("saved");
        let tried_off = SynSettings { family_safe: false, temperature: 0.3, ..Default::default() };
        let kept = keep_family_safe_as_filed(vault, tried_off);
        assert!(kept.family_safe, "a save switched family-safe off");
        assert_eq!(kept.temperature, 0.3, "the rest of the save still goes through");

        let off = SynSettings::default();
        crate::syn::settings::save_settings(vault, &off).expect("saved");
        let tried_on = SynSettings { family_safe: true, ..Default::default() };
        assert!(!keep_family_safe_as_filed(vault, tried_on).family_safe);
    }

    /// The one prompt that skips `standing_instructions` carries it too.
    #[test]
    fn narrating_a_person_asks_for_family_safe_answers() {
        let source = include_str!("syn.rs");
        let body = source.split("pub async fn syn_narrate_person(").nth(1).expect("exists");
        let body = body.split("\n}\n").next().expect("body");
        assert!(body.contains("family_safe::is_on("));
        assert!(body.contains("family_safe::system_message("));
    }

    /// Syn on a board skips `standing_instructions` as well, and carries it too.
    #[test]
    fn board_assist_asks_for_family_safe_answers() {
        let source = include_str!("syn.rs");
        let body = source.split("pub async fn syn_board_assist(").nth(1).expect("exists");
        let body = body.split("\n}\n").next().expect("body");
        assert!(body.contains("family_safe::is_on("));
        assert!(body.contains("family_safe::system_message("));
    }
}

#[cfg(test)]
mod board_assist_retry {
    #[test]
    fn only_a_refused_schema_is_asked_again_without_it() {
        assert!(super::schema_refused("HTTP 400: response_format json_schema is not supported"));
        assert!(!super::schema_refused("The model went silent for 300s (timed out)"));
        assert!(!super::schema_refused("connection refused"));
    }
}
