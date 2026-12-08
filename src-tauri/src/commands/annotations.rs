use crate::commands::bibtex::load_source_root_paths;
use crate::state::AppState;
use papero_core::config::InkTranscriptionMode;
use papero_core::credentials::load_secret_key;
use papero_core::db::repos::annotations::{
    count_total_annotations, create_annotation_for_file, delete_annotation,
    embed_single_annotation, export_annotations_markdown, get_annotation_by_id,
    list_all_ink_annotations, list_annotations_for_file, lookup_document_id_for_file,
    lookup_file_id_for_hash, lookup_page_aspect_for_file, search_annotations_hybrid,
    set_annotation_ink_transcript, set_document_reading_status, set_document_starred,
    toggle_page_bookmark, update_annotation, upsert_reading_state_for_file, AnnotationSearchHit,
    AnnotationSemanticSearchContext, FileAnnotation, FileReadingState, NewFileAnnotation,
    ReadingStatePatch, UpdateFileAnnotation,
};
use papero_core::db::repos::docs::get_file_viewer_info;
use papero_core::extract::ink_ocr::{
    system_ink_ocr_status, transcribe_ink_strokes, transcribe_ink_with_custom_command,
    SystemInkOcrStatus,
};
use papero_core::llm::{transcribe_handwritten_ink_with_llm, LlmProvider};
use papero_core::metadata::io::write_bibtex_file_atomically;
use papero_core::ml::{
    profile_is_ready, resolved_onnxruntime_path, ModelProfile, OnnxEmbedder, OnnxReranker,
};
use papero_core::viewer::pdf_export::{export_annotated_pdf_copy, AnnotatedPdfExportReport};
use serde::Serialize;
use std::path::Path;
use std::sync::Arc;
use tauri::{Emitter, State};

#[derive(Debug, Clone, Serialize)]
pub struct InkBatchOcrReport {
    pub total: usize,
    pub transcribed: usize,
}

#[derive(Debug, Clone, Serialize)]
struct AnnotationUpdatedEvent {
    file_id: Option<i64>,
    blake3_hash: String,
    annotation_id: i64,
}

fn emit_annotation_updated(state: &AppState, file_id: Option<i64>, blake3_hash: String, annotation_id: i64) {
    if let Ok(guard) = state.app_handle.lock() {
        if let Some(app) = guard.as_ref() {
            let _ = app.emit(
                "papero://annotation-updated",
                AnnotationUpdatedEvent {
                    file_id,
                    blake3_hash,
                    annotation_id,
                },
            );
        }
    }
}

async fn run_ink_ocr_for_annotation(
    state: &Arc<AppState>,
    file_id: Option<i64>,
    ann: &FileAnnotation,
) -> String {
    if ann.kind != "ink" || ann.strokes.is_empty() {
        return String::new();
    }
    let cfg = state.config.read().expect("config poisoned").clone();
    let mode = cfg.ink_transcription_mode;
    if mode == InkTranscriptionMode::Disabled {
        return String::new();
    }
    let mut transcript = String::new();

    if mode == InkTranscriptionMode::VisionLlm && cfg.llm_provider != LlmProvider::Disabled {
        if let Some(img_url) = ann.image_data_url.clone() {
            let doc_id_opt = if let Some(fid) = file_id {
                let db = Arc::clone(&state.db);
                tokio::task::spawn_blocking(move || {
                    let r = db.reader();
                    lookup_document_id_for_file(&r, fid).ok().flatten()
                })
                .await
                .ok()
                .flatten()
            } else {
                None
            };
            if let Some(doc_id) = doc_id_opt {
                let key = if cfg.llm_provider.is_cloud() {
                    cfg.llm_provider
                        .keyring_account_key()
                        .and_then(|acct| load_secret_key(acct).ok().flatten())
                } else {
                    None
                };
                match transcribe_handwritten_ink_with_llm(
                    Some(&state.db),
                    &cfg,
                    key.as_ref(),
                    doc_id,
                    &img_url,
                    None,
                )
                .await
                {
                    Ok(t) => transcript = t,
                    Err(err) => {
                        tracing::debug!(
                            error = %err,
                            "Vision LLM ink transcription unavailable; falling back to local OS OCR"
                        );
                    }
                }
            }
        }
    }

    // Custom external CLI OCR command (available on Linux/Ubuntu, macOS, and Windows)
    if transcript.is_empty() && mode == InkTranscriptionMode::CustomCommand {
        if let Some(cmd_tpl) = cfg
            .ink_ocr_command
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
        {
            let db = Arc::clone(&state.db);
            let strokes = ann.strokes.clone();
            let page_ord = ann.page_ord;
            if let Ok(Ok(t)) = tokio::task::spawn_blocking(move || {
                let aspect = if let Some(fid) = file_id {
                    let r = db.reader();
                    lookup_page_aspect_for_file(&r, fid, page_ord)
                } else {
                    0.707
                };
                transcribe_ink_with_custom_command(&strokes, aspect, &cmd_tpl)
            })
            .await
            {
                transcript = t;
            }
        }
    }

    // Default `SystemOcr` or graceful fallback when `VisionLlm`/`CustomCommand` produced no text
    if transcript.is_empty() {
        let db = Arc::clone(&state.db);
        let strokes = ann.strokes.clone();
        let page_ord = ann.page_ord;
        let lang = cfg.ui_language.clone();
        let custom_fallback = cfg
            .ink_ocr_command
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        if let Ok(Ok(t)) = tokio::task::spawn_blocking(move || {
            let aspect = if let Some(fid) = file_id {
                let r = db.reader();
                lookup_page_aspect_for_file(&r, fid, page_ord)
            } else {
                0.707
            };
            let sys = transcribe_ink_strokes(&strokes, aspect, &lang)?;
            if !sys.is_empty() {
                Ok(sys)
            } else if let Some(cmd_tpl) = custom_fallback {
                transcribe_ink_with_custom_command(&strokes, aspect, &cmd_tpl)
            } else {
                Ok(String::new())
            }
        })
        .await
        {
            transcript = t;
        }
    }

    transcript
}

async fn embed_annotation_if_ready(state: &Arc<AppState>, ann_id: i64) {
    let cfg = state.config.read().expect("config poisoned").clone();
    let profile = ModelProfile::from_str_lossy(&cfg.ml_profile);
    let ort_ready = resolved_onnxruntime_path(cfg.onnxruntime_lib_path.as_deref()).is_some();
    let models_ready = profile_is_ready(&state.paths.models_dir, profile);
    if ort_ready && models_ready {
        let st = Arc::clone(state);
        let ort_lib = cfg.onnxruntime_lib_path.clone();
        let threads = cfg.max_worker_threads.max(1);
        let _ = tokio::task::spawn_blocking(move || {
            let models_dir = st.paths.models_dir.clone();
            let _ = embed_single_annotation(
                &st.db,
                ann_id,
                profile,
                st.embedder_slot.as_ref(),
                || OnnxEmbedder::load_isolated(&models_dir, profile, ort_lib.as_deref(), threads),
            );
        })
        .await;
    }
}

/// Spawns a non-blocking background task to:
/// 1. Transcribe handwritten ink strokes (OS native recognizer by default, or optional Vision LLM),
/// 2. Compute & cache the local ONNX semantic embedding for the annotation (only when ML profile is ready),
/// 3. Emit `papero://annotation-updated` so the viewer sidebar updates seamlessly.
fn spawn_annotation_postprocess(
    state: Arc<AppState>,
    file_id: Option<i64>,
    ann: FileAnnotation,
    run_ink_ocr: bool,
) {
    tauri::async_runtime::spawn(async move {
        let mut transcript_updated = false;

        if run_ink_ocr && ann.kind == "ink" && !ann.strokes.is_empty() {
            let transcript = run_ink_ocr_for_annotation(&state, file_id, &ann).await;
            if !transcript.is_empty() {
                let db = Arc::clone(&state.db);
                let ann_id = ann.id;
                if let Ok(Ok(Some(_))) = tokio::task::spawn_blocking(move || {
                    let w = db.writer();
                    if get_annotation_by_id(&w, ann_id)?.is_some() {
                        set_annotation_ink_transcript(&w, ann_id, &transcript)
                    } else {
                        Ok(None)
                    }
                })
                .await
                {
                    transcript_updated = true;
                }
            }
        }

        embed_annotation_if_ready(&state, ann.id).await;

        if transcript_updated {
            state.schedule_auto_backup();
            emit_annotation_updated(&state, file_id, ann.blake3_hash, ann.id);
        }
    });
}

#[tauri::command]
pub async fn get_ink_ocr_status_cmd() -> Result<SystemInkOcrStatus, String> {
    Ok(system_ink_ocr_status())
}

#[tauri::command]
pub async fn list_file_annotations_cmd(
    state: State<'_, Arc<AppState>>,
    file_id: i64,
) -> Result<Vec<FileAnnotation>, String> {
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let r = db.reader();
        list_annotations_for_file(&r, file_id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn create_file_annotation_cmd(
    state: State<'_, Arc<AppState>>,
    file_id: i64,
    input: NewFileAnnotation,
) -> Result<FileAnnotation, String> {
    let run_ink_ocr = input.kind.eq_ignore_ascii_case("ink") && input.ink_transcript.trim().is_empty();
    let db = Arc::clone(&state.db);
    let ann = tokio::task::spawn_blocking(move || {
        let w = db.writer();
        create_annotation_for_file(&w, file_id, &input).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    state.schedule_auto_backup();
    spawn_annotation_postprocess(Arc::clone(&state), Some(file_id), ann.clone(), run_ink_ocr);
    Ok(ann)
}

#[tauri::command]
pub async fn update_file_annotation_cmd(
    state: State<'_, Arc<AppState>>,
    annotation_id: i64,
    patch: UpdateFileAnnotation,
) -> Result<FileAnnotation, String> {
    let run_ink_ocr = patch.strokes.is_some() && patch.ink_transcript.is_none();
    let db = Arc::clone(&state.db);
    let (ann, file_id_opt) = tokio::task::spawn_blocking(move || -> Result<(FileAnnotation, Option<i64>), String> {
        let w = db.writer();
        let updated = update_annotation(&w, annotation_id, &patch).map_err(|e| e.to_string())?;
        let fid = lookup_file_id_for_hash(&w, &updated.blake3_hash).ok().flatten();
        Ok((updated, fid))
    })
    .await
    .map_err(|e| e.to_string())??;
    state.schedule_auto_backup();
    spawn_annotation_postprocess(
        Arc::clone(&state),
        file_id_opt,
        ann.clone(),
        run_ink_ocr && ann.kind == "ink",
    );
    Ok(ann)
}

#[tauri::command]
pub async fn delete_file_annotation_cmd(
    state: State<'_, Arc<AppState>>,
    annotation_id: i64,
) -> Result<(), String> {
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let w = db.writer();
        delete_annotation(&w, annotation_id).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    state.schedule_auto_backup();
    Ok(())
}

#[tauri::command]
pub async fn toggle_page_bookmark_cmd(
    state: State<'_, Arc<AppState>>,
    file_id: i64,
    page_ord: u32,
    label: Option<String>,
) -> Result<Option<FileAnnotation>, String> {
    let db = Arc::clone(&state.db);
    let res = tokio::task::spawn_blocking(move || {
        let w = db.writer();
        toggle_page_bookmark(&w, file_id, page_ord, label.as_deref()).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    state.schedule_auto_backup();
    if let Some(ref created) = res {
        spawn_annotation_postprocess(Arc::clone(&state), Some(file_id), created.clone(), false);
    }
    Ok(res)
}

#[tauri::command]
pub async fn search_annotations_cmd(
    state: State<'_, Arc<AppState>>,
    query: String,
    file_id: Option<i64>,
) -> Result<Vec<AnnotationSearchHit>, String> {
    let st = Arc::clone(&state);
    tokio::task::spawn_blocking(move || {
        // Strict zero-note gate: return immediately before inspecting ML models or config.
        {
            let r = st.db.reader();
            if count_total_annotations(&r).map_err(|e| e.to_string())? == 0 {
                return Ok(Vec::new());
            }
        }

        let cfg = st.config.read().expect("config poisoned").clone();
        let profile = ModelProfile::from_str_lossy(&cfg.ml_profile);
        let ort_ready = resolved_onnxruntime_path(cfg.onnxruntime_lib_path.as_deref()).is_some();
        let models_ready = profile_is_ready(&st.paths.models_dir, profile);

        if ort_ready && models_ready && !query.trim().is_empty() {
            let _pause = AppState::pause_embed_for_batch(&st);
            let models_dir = st.paths.models_dir.clone();
            let ort_lib = cfg.onnxruntime_lib_path.clone();
            let threads = cfg.max_worker_threads.clamp(2, 8);
            let models_dir_rr = models_dir.clone();
            let ort_lib_rr = ort_lib.clone();

            let ctx = AnnotationSemanticSearchContext {
                profile,
                embedder_slot: st.embedder_slot.as_ref(),
                embedder_loader: || {
                    OnnxEmbedder::load_isolated(&models_dir, profile, ort_lib.as_deref(), threads)
                },
                reranker_slot: if cfg.reranker_enabled {
                    Some(st.reranker_slot.as_ref())
                } else {
                    None
                },
                reranker_loader: if cfg.reranker_enabled {
                    Some(move || {
                        OnnxReranker::load_isolated(
                            &models_dir_rr,
                            profile,
                            ort_lib_rr.as_deref(),
                            threads,
                        )
                    })
                } else {
                    None
                },
            };
            search_annotations_hybrid(&st.db, &query, file_id, Some(ctx))
                .map_err(|e| e.to_string())
        } else {
            type LoaderFn<T> = fn() -> papero_core::error::Result<T>;
            let none_ctx: Option<
                AnnotationSemanticSearchContext<'_, LoaderFn<OnnxEmbedder>, LoaderFn<OnnxReranker>>,
            > = None;
            search_annotations_hybrid(&st.db, &query, file_id, none_ctx).map_err(|e| e.to_string())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn export_annotations_markdown_cmd(
    state: State<'_, Arc<AppState>>,
    file_id: Option<i64>,
    file_path: Option<String>,
) -> Result<String, String> {
    let st = Arc::clone(&state);
    tokio::task::spawn_blocking(move || {
        let md = {
            let r = st.db.reader();
            export_annotations_markdown(&r, file_id).map_err(|e| e.to_string())?
        };
        if let Some(p) = file_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let roots = load_source_root_paths(&st);
            write_bibtex_file_atomically(Path::new(p), &md, &roots).map_err(|e| e.to_string())?;
        }
        Ok(md)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn count_total_annotations_cmd(
    state: State<'_, Arc<AppState>>,
) -> Result<usize, String> {
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let r = db.reader();
        count_total_annotations(&r).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn upsert_reading_state_cmd(
    state: State<'_, Arc<AppState>>,
    file_id: i64,
    patch: ReadingStatePatch,
) -> Result<FileReadingState, String> {
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let w = db.writer();
        upsert_reading_state_for_file(&w, file_id, &patch).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn set_document_reading_status_cmd(
    state: State<'_, Arc<AppState>>,
    document_id: i64,
    status: String,
) -> Result<(), String> {
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let w = db.writer();
        set_document_reading_status(&w, document_id, &status).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    state.schedule_auto_backup();
    Ok(())
}

#[tauri::command]
pub async fn set_document_starred_cmd(
    state: State<'_, Arc<AppState>>,
    document_id: i64,
    starred: bool,
) -> Result<(), String> {
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let w = db.writer();
        set_document_starred(&w, document_id, starred).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    state.schedule_auto_backup();
    Ok(())
}

#[tauri::command]
pub async fn export_annotated_pdf_cmd(
    state: State<'_, Arc<AppState>>,
    file_id: i64,
    output_path: String,
) -> Result<AnnotatedPdfExportReport, String> {
    let out = output_path.trim().to_string();
    if out.is_empty() {
        return Err("Percorso di destinazione PDF mancante.".to_string());
    }
    let st = Arc::clone(&state);
    tokio::task::spawn_blocking(move || {
        let info = {
            let r = st.db.reader();
            get_file_viewer_info(&r, file_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("file {file_id} not found"))?
        };
        if !info.format.eq_ignore_ascii_case("pdf") {
            return Err("L'esportazione della copia annotata è supportata solo per file PDF.".to_string());
        }
        if !info.is_available {
            return Err("Cartella sorgente non raggiungibile.".to_string());
        }
        let anns = {
            let r = st.db.reader();
            list_annotations_for_file(&r, file_id).map_err(|e| e.to_string())?
        };
        let roots = load_source_root_paths(&st);
        let pdfium_path = st
            .config
            .read()
            .expect("config poisoned")
            .pdfium_lib_path
            .clone();
        export_annotated_pdf_copy(
            Path::new(&info.abs_path),
            Path::new(&out),
            &anns,
            &roots,
            pdfium_path.as_deref(),
        )
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn retranscribe_ink_annotation_cmd(
    state: State<'_, Arc<AppState>>,
    annotation_id: i64,
) -> Result<FileAnnotation, String> {
    let st = Arc::clone(&state);
    let (ann, file_id_opt) = tokio::task::spawn_blocking(move || -> Result<(FileAnnotation, Option<i64>), String> {
        let r = st.db.reader();
        let ann = get_annotation_by_id(&r, annotation_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("annotation {annotation_id} not found"))?;
        let fid = lookup_file_id_for_hash(&r, &ann.blake3_hash).ok().flatten();
        Ok((ann, fid))
    })
    .await
    .map_err(|e| e.to_string())??;

    if ann.kind != "ink" || ann.strokes.is_empty() {
        return Ok(ann);
    }

    let st_arc = Arc::clone(&state);
    let transcript = run_ink_ocr_for_annotation(&st_arc, file_id_opt, &ann).await;
    if transcript.is_empty() {
        return Ok(ann);
    }

    let db = Arc::clone(&state.db);
    let updated = tokio::task::spawn_blocking(move || -> Result<FileAnnotation, String> {
        let w = db.writer();
        set_annotation_ink_transcript(&w, annotation_id, &transcript)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("annotation {annotation_id} not found"))
    })
    .await
    .map_err(|e| e.to_string())??;

    embed_annotation_if_ready(&st_arc, updated.id).await;
    state.schedule_auto_backup();
    emit_annotation_updated(&state, file_id_opt, updated.blake3_hash.clone(), updated.id);
    Ok(updated)
}

#[tauri::command]
pub async fn retranscribe_all_ink_annotations_cmd(
    state: State<'_, Arc<AppState>>,
    only_empty: Option<bool>,
) -> Result<InkBatchOcrReport, String> {
    let only_empty = only_empty.unwrap_or(false);
    let st_arc = Arc::clone(&state);
    let items: Vec<(FileAnnotation, Option<i64>)> = {
        let db = Arc::clone(&state.db);
        tokio::task::spawn_blocking(move || -> Result<Vec<(FileAnnotation, Option<i64>)>, String> {
            let r = db.reader();
            let anns = list_all_ink_annotations(&r, only_empty).map_err(|e| e.to_string())?;
            let mut out = Vec::with_capacity(anns.len());
            for a in anns {
                let fid = lookup_file_id_for_hash(&r, &a.blake3_hash).ok().flatten();
                out.push((a, fid));
            }
            Ok(out)
        })
        .await
        .map_err(|e| e.to_string())??
    };

    let total = items.len();
    if total == 0 {
        return Ok(InkBatchOcrReport {
            total: 0,
            transcribed: 0,
        });
    }

    let mut transcribed = 0usize;
    for (ann, file_id_opt) in items {
        if ann.strokes.is_empty() {
            continue;
        }
        let transcript = run_ink_ocr_for_annotation(&st_arc, file_id_opt, &ann).await;
        if transcript.is_empty() {
            continue;
        }
        let db = Arc::clone(&state.db);
        let ann_id = ann.id;
        let saved = tokio::task::spawn_blocking(move || -> Result<Option<FileAnnotation>, String> {
            let w = db.writer();
            if get_annotation_by_id(&w, ann_id)
                .map_err(|e| e.to_string())?
                .is_some()
            {
                set_annotation_ink_transcript(&w, ann_id, &transcript).map_err(|e| e.to_string())
            } else {
                Ok(None)
            }
        })
        .await
        .map_err(|e| e.to_string())??;
        if let Some(updated) = saved {
            transcribed += 1;
            embed_annotation_if_ready(&st_arc, updated.id).await;
            emit_annotation_updated(&state, file_id_opt, updated.blake3_hash, updated.id);
        }
    }

    if transcribed > 0 {
        state.schedule_auto_backup();
    }
    Ok(InkBatchOcrReport { total, transcribed })
}
