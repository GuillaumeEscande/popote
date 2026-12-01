//! `popote`: the recipe collector CLI.

mod config;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::IsTerminal;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use clap::{Parser, Subcommand};
use popote_catalog::Catalog;
use popote_core::roll::{RollRequest, roll};
use popote_pipeline::{Context, RunOptions, STAGES, Settings, Translator};
use popote_sources::{HttpConfig, HttpCtx, Source};
use popote_store::{PipelineStore, SqliteStore};

use crate::config::Config;

#[derive(Parser)]
#[command(name = "popote", version, about = "Collecteur de recettes Popote")]
struct Cli {
    /// Fichier de configuration.
    #[arg(
        long,
        short,
        global = true,
        default_value = "popote.toml",
        env = "POPOTE_CONFIG"
    )]
    config: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Crée les bases, enregistre les sources et le placard.
    Init,
    /// Liste les sources configurées et leur avancement.
    Sources,
    /// Découvre de nouveaux items (sans les traiter).
    Collect {
        /// Sources à interroger (toutes par défaut).
        #[arg(long, short)]
        source: Vec<String>,
        /// Nombre maximum d'items découverts par source.
        #[arg(long, short, default_value_t = 50)]
        limit: usize,
        /// Repartir du début de la source (les items connus sont dédoublonnés).
        #[arg(long)]
        reset: bool,
    },
    /// Classe les recettes extraites et retient les meilleures de chaque base (D10).
    Select {
        #[arg(long, short)]
        source: Option<String>,
        /// Plafond par base (défaut : [select] max_recipes_per_source).
        #[arg(long)]
        max: Option<usize>,
    },
    /// Agit sur une étape du pipeline.
    Stage {
        #[command(subcommand)]
        action: StageCmd,
    },
    /// Découverte + toutes les étapes en parallèle, jusqu'à épuisement.
    Run {
        #[arg(long, short)]
        source: Vec<String>,
        /// Items découverts par source (0 : ne rien découvrir, traiter la file).
        #[arg(long, short, default_value_t = 20)]
        limit: usize,
    },
    /// Compteurs par source et par étape, file d'attente, erreurs récentes.
    Status {
        /// Nombre d'erreurs récentes affichées.
        #[arg(long, default_value_t = 5)]
        errors: usize,
    },
    /// Liste les recettes publiées.
    List {
        #[arg(long, short, default_value_t = 20)]
        limit: usize,
    },
    /// Affiche une recette (id, ou `source:identifiant`).
    Show {
        id: String,
        /// Montre l'historique des étapes de l'item.
        #[arg(long)]
        trace: bool,
    },
    /// Recherche plein texte.
    Search {
        query: Vec<String>,
        #[arg(long, short, default_value_t = 10)]
        limit: usize,
    },
    /// Lance le dé : une recette avec ce que tu as sous la main.
    Roll {
        ingredients: Vec<String>,
        #[arg(long)]
        seed: Option<u64>,
        /// Nombre de meilleures recettes parmi lesquelles tirer.
        #[arg(long, default_value_t = 8)]
        pool: usize,
        /// Affiche le classement et les scores.
        #[arg(long)]
        explain: bool,
    },
    /// Dictionnaire d'ingrédients.
    Ingredients {
        #[command(subcommand)]
        action: Option<IngredientCmd>,
        /// Seulement ceux à revoir.
        #[arg(long)]
        review: bool,
        #[arg(long, short, default_value_t = 30)]
        limit: usize,
    },
    /// Copie compacte de la base publiée (snapshot pour l'API).
    Export {
        #[arg(long, short)]
        out: PathBuf,
    },
}

#[derive(Subcommand)]
enum StageCmd {
    /// Vide la file d'une étape.
    Run {
        stage: String,
        #[arg(long, short)]
        limit: Option<usize>,
    },
    /// Remet en file les items dont la sortie est absente ou obsolète pour la
    /// version courante de l'étape (nouveau prompt, nouveau modèle…).
    Requeue {
        stage: String,
        /// Seulement les items en échec (dernier résultat), quelle que soit leur version.
        #[arg(long)]
        failed: bool,
        /// Seulement les items rejetés (ex. pages introuvables à réessayer).
        #[arg(long)]
        rejected: bool,
        /// Tout recalculer, même ce qui est à jour.
        /// Sans option : les items dont le résultat date d'une ancienne version.
        #[arg(long)]
        all: bool,
        #[arg(long, short)]
        source: Option<String>,
    },
    /// Liste les étapes et leur version courante.
    List,
}

#[derive(Subcommand)]
enum IngredientCmd {
    /// Fusionne l'ingrédient `from` dans `into`.
    Merge { from: String, into: String },
    /// Marque un ingrédient comme vérifié.
    Ok { id: String },
    /// Corrige à la main la catégorie et le parent d'un ingrédient (marqué
    /// vérifié : `rebuild` et `classify` le conservent).
    /// Ex. `popote ingredients set fromage-blanc produit_laitier --root`.
    Set {
        id: String,
        category: String,
        /// Parent générique (ex. `fromage`).
        #[arg(long, conflicts_with = "root")]
        parent: Option<String>,
        /// Aucun parent : l'ingrédient est une famille à lui seul.
        #[arg(long)]
        root: bool,
    },
    /// Supprime les ingrédients créés automatiquement qu'aucune recette n'utilise plus.
    Prune,
    /// Reconstruit le dictionnaire automatique (après un changement des règles
    /// de normalisation) : oublie les ingrédients non revus et remet toutes les
    /// recettes en file pour `resolve` puis `publish`. Sans LLM.
    Rebuild,
    /// Catégorie et parent générique de chaque ingrédient par le LLM
    /// (`emmental` → `fromage`), utilisés par le dé et le placard.
    Classify {
        #[arg(long, short, default_value_t = 400)]
        limit: usize,
        #[arg(long, default_value_t = 40)]
        batch: usize,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()),
        )
        .with_target(false)
        .with_writer(std::io::stderr)
        .compact()
        .init();

    let cli = Cli::parse();
    let cfg = Config::load(&cli.config)?;
    let ctx = Arc::new(build_context(&cfg)?);

    match cli.command {
        Command::Init => init(&cfg, &ctx),
        Command::Sources => sources(&ctx),
        Command::Collect {
            source,
            limit,
            reset,
        } => {
            if reset {
                register_sources(&ctx)?;
                for name in selected_sources(&ctx, &source)? {
                    if let Some(row) = ctx.store.sources()?.into_iter().find(|s| s.name == name) {
                        ctx.store.set_source_cursor(row.id, None, false)?;
                    }
                }
            }
            collect(&ctx, &source, limit).await
        }
        Command::Select { source, max } => select(&ctx, source.as_deref(), max),
        Command::Stage { action } => stage(ctx, action).await,
        Command::Run { source, limit } => run(ctx, &source, limit).await,
        Command::Status { errors } => status(&ctx, errors),
        Command::List { limit } => list(&ctx, limit),
        Command::Show { id, trace } => show(&ctx, &id, trace),
        Command::Search { query, limit } => search(&ctx, &query.join(" "), limit),
        Command::Roll {
            ingredients,
            seed,
            pool,
            explain,
        } => dice(&ctx, &ingredients, seed, pool, explain),
        Command::Ingredients {
            action,
            review,
            limit,
        } => ingredients(&ctx, action, review, limit).await,
        Command::Export { out } => {
            ctx.catalog.export(&out)?;
            let size = std::fs::metadata(&out)?.len();
            println!("Snapshot écrit : {} ({} Ko)", out.display(), size / 1024);
            Ok(())
        }
    }
}

fn build_context(cfg: &Config) -> Result<Context> {
    let store: Arc<dyn PipelineStore> =
        Arc::new(SqliteStore::open(&cfg.paths.pipeline_db, &cfg.paths.blobs)?);
    let catalog = Arc::new(Catalog::open(&cfg.paths.catalog)?);
    let http = Arc::new(HttpCtx::new(HttpConfig {
        user_agent: cfg.collect.user_agent.clone(),
        min_interval: Duration::from_secs_f64(1.0 / cfg.collect.requests_per_second.max(0.01)),
        timeout: Duration::from_secs(cfg.collect.timeout_secs),
        max_retries: 4,
    })?);
    let llm = Some(Arc::from(popote_llm::client(cfg.llm.client.clone())?));
    let mut sources: HashMap<String, Arc<dyn Source>> = HashMap::new();
    for sc in cfg.source_configs()? {
        if sc.enabled {
            let name = sc.name.clone();
            sources.insert(
                name.clone(),
                Arc::from(popote_sources::build(sc).with_context(|| format!("source {name}"))?),
            );
        }
    }
    let translator = match cfg.translation.provider.as_str() {
        "none" => Translator::None,
        "llm" => Translator::Llm,
        "structure" => Translator::Structure,
        other => bail!("unknown translation provider `{other}` (none|llm|structure)"),
    };
    Ok(Context {
        store,
        catalog,
        http,
        llm,
        sources,
        settings: Settings {
            prompts_dir: cfg.paths.prompts.clone(),
            structure_prompt: cfg.llm.structure_prompt.clone(),
            translate_prompt: cfg.llm.translate_prompt.clone(),
            translator,
            llm_parallel: cfg.llm.parallel,
            llm_max_attempts: cfg.llm.max_attempts,
            min_quality: cfg.publish.min_quality,
            select_max_per_source: cfg.select.max_recipes_per_source,
            select_split_by_country: cfg.select.split_by == "country",
        },
    })
}

fn register_sources(ctx: &Context) -> Result<()> {
    for (name, src) in &ctx.sources {
        let c = src.config();
        let json = serde_json::to_string(&c.options)?;
        ctx.store
            .upsert_source(name, &c.adapter, &json, &c.lang, &c.license)?;
    }
    Ok(())
}

fn init(cfg: &Config, ctx: &Context) -> Result<()> {
    register_sources(ctx)?;
    let pantry = cfg.pantry()?;
    ctx.catalog.seed_pantry(&pantry)?;
    println!("Bases prêtes :");
    println!("  pipeline : {}", cfg.paths.pipeline_db.display());
    println!("  blobs    : {}", cfg.paths.blobs.display());
    println!("  catalogue: {}", cfg.paths.catalog.display());
    println!(
        "{} sources enregistrées, placard de {} ingrédients.",
        ctx.sources.len(),
        pantry.len()
    );
    Ok(())
}

fn sources(ctx: &Context) -> Result<()> {
    register_sources(ctx)?;
    println!(
        "{:<26} {:<10} {:<5} {:<10} LICENCE",
        "SOURCE", "ADAPTER", "LANG", "ÉTAT"
    );
    for s in ctx.store.sources()? {
        let state = if s.exhausted {
            "épuisée".to_string()
        } else if s.cursor.is_some() {
            "en cours".to_string()
        } else {
            "nouvelle".to_string()
        };
        println!(
            "{:<26} {:<10} {:<5} {:<10} {}",
            s.name, s.adapter, s.lang, state, s.license
        );
    }
    Ok(())
}

fn selected_sources(ctx: &Context, wanted: &[String]) -> Result<Vec<String>> {
    if wanted.is_empty() {
        let mut all: Vec<String> = ctx.sources.keys().cloned().collect();
        all.sort();
        return Ok(all);
    }
    for w in wanted {
        ctx.source(w)?;
    }
    Ok(wanted.to_vec())
}

async fn collect(ctx: &Context, wanted: &[String], limit: usize) -> Result<()> {
    register_sources(ctx)?;
    for name in selected_sources(ctx, wanted)? {
        match popote_pipeline::discover(ctx, &name, limit).await {
            Ok(r) => println!(
                "{:<26} {} listés, {} nouveaux, {} modifiés{}",
                r.source,
                r.listed,
                r.new,
                r.changed,
                if r.exhausted {
                    " (source épuisée)"
                } else {
                    ""
                }
            ),
            Err(e) => println!("{name:<26} erreur : {e:#}"),
        }
    }
    Ok(())
}

fn select(ctx: &Context, source: Option<&str>, max: Option<usize>) -> Result<()> {
    let reports = popote_pipeline::run_select(ctx, source, max)?;
    let max = max.unwrap_or(ctx.settings.select_max_per_source);
    println!(
        "{:<26} {:>9} {:>8} {:>9} {:>9}  CLASSEMENT",
        "SOURCE", "EXTRAITES", "RETENUES", "NOUVELLES", "HORS QUOTA"
    );
    for r in reports {
        let by: Vec<String> = r
            .partitions
            .iter()
            .map(|(k, v)| {
                if k == "*" {
                    v.clone()
                } else {
                    format!("{k}:{v}")
                }
            })
            .collect();
        println!(
            "{:<26} {:>9} {:>8} {:>9} {:>9}  {}",
            r.source,
            r.candidates,
            r.alive + r.newly_selected,
            r.newly_selected,
            r.skipped,
            by.join(", ")
        );
    }
    println!(
        "\nPlafond : {max} recettes par base. Les nouvelles retenues sont en file pour `translate`."
    );
    Ok(())
}

async fn stage(ctx: Arc<Context>, action: StageCmd) -> Result<()> {
    match action {
        StageCmd::List => {
            for s in ctx.stages()? {
                if s.name() == "translate" {
                    println!(
                        "{:<10} {:<40} barrière : {} recettes max par base",
                        "select",
                        popote_pipeline::select::SELECT_VERSION,
                        ctx.settings.select_max_per_source
                    );
                }
                println!(
                    "{:<10} {:<40} parallélisme {}",
                    s.name(),
                    s.version(),
                    s.concurrency()
                );
            }
        }
        StageCmd::Run { stage, limit } => {
            let r = popote_pipeline::run_stage(ctx.clone(), &stage, &RunOptions { limit }).await?;
            println!(
                "{stage}: {} traités — {} ok, {} déjà à jour, {} rejetés, {} en échec ({:.1}s)",
                r.processed,
                r.ok,
                r.skipped,
                r.rejected,
                r.failed,
                r.elapsed.as_secs_f64()
            );
        }
        StageCmd::Requeue {
            stage,
            failed,
            rejected,
            all,
            source,
        } => {
            if popote_pipeline::BARRIERS.contains(&stage.as_str()) {
                bail!("`{stage}` is a barrier: run `popote select` instead");
            }
            let st = ctx.stage(&stage)?;
            let up = popote_pipeline::stages_upstream(&stage);
            let n = if all {
                ctx.store.requeue_outdated(
                    &stage,
                    up,
                    &st.version(),
                    &["ok", "rejected", "failed"],
                    source.as_deref(),
                )?
            } else if failed || rejected {
                let statuses: Vec<&str> = [("failed", failed), ("rejected", rejected)]
                    .into_iter()
                    .filter_map(|(s, on)| on.then_some(s))
                    .collect();
                ctx.store
                    .requeue_status(&stage, up, &statuses, source.as_deref())?
            } else {
                ctx.store
                    .requeue_outdated(&stage, up, &st.version(), &[], source.as_deref())?
            };
            println!(
                "{n} items remis en file pour `{stage}` (version {}).",
                st.version()
            );
        }
    }
    Ok(())
}

async fn run(ctx: Arc<Context>, wanted: &[String], limit: usize) -> Result<()> {
    register_sources(&ctx)?;
    if limit > 0 {
        collect(&ctx, wanted, limit).await?;
    }
    let progress = if std::io::stderr().is_terminal() {
        let ctx = ctx.clone();
        Some(tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(3)).await;
                let queued: BTreeMap<String, u64> = ctx
                    .store
                    .queued_counts()
                    .unwrap_or_default()
                    .into_iter()
                    .collect();
                let line: Vec<String> = STAGES
                    .iter()
                    .map(|s| format!("{s} {}", queued.get(*s).copied().unwrap_or(0)))
                    .collect();
                let published = ctx.catalog.stats().map(|s| s.recipes).unwrap_or(0);
                eprintln!("  ⏳ file : {} │ publiées : {published}", line.join(" · "));
            }
        }))
    } else {
        None
    };
    let report = popote_pipeline::run_pipeline(ctx.clone(), &RunOptions { limit: None }).await?;
    if let Some(p) = progress {
        p.abort();
    }
    println!(
        "\n{:<10} {:>6} {:>6} {:>8} {:>8} {:>7} {:>9}",
        "ÉTAPE", "TRAITÉ", "OK", "À JOUR", "REJETÉ", "ÉCHEC", "DURÉE"
    );
    for s in STAGES {
        if let Some(r) = report.get(*s) {
            println!(
                "{:<10} {:>6} {:>6} {:>8} {:>8} {:>7} {:>8.1}s",
                s,
                r.processed,
                r.ok,
                r.skipped,
                r.rejected,
                r.failed,
                r.elapsed.as_secs_f64()
            );
        }
    }
    let st = ctx.catalog.stats()?;
    println!(
        "\nCatalogue : {} recettes, {} ingrédients ({} à revoir).",
        st.recipes, st.ingredients, st.ingredients_to_review
    );
    Ok(())
}

fn status(ctx: &Context, errors: usize) -> Result<()> {
    let counts = ctx.store.stage_counts()?;
    let mut table: BTreeMap<String, BTreeMap<String, (u64, u64, u64)>> = BTreeMap::new();
    for c in counts {
        let cell = table
            .entry(c.source)
            .or_default()
            .entry(c.stage)
            .or_default();
        match c.status.as_str() {
            "ok" => cell.0 += c.count,
            "rejected" | "skipped" => cell.1 += c.count,
            _ => cell.2 += c.count,
        }
    }
    println!("Artefacts par source et par étape (ok / rejetés ou hors quota / échecs) :\n");
    print!("{:<26}", "SOURCE");
    for s in STAGES {
        print!("{s:>13}");
    }
    println!();
    for (source, stages) in &table {
        print!("{source:<26}");
        for s in STAGES {
            let (ok, rej, fail) = stages.get(*s).copied().unwrap_or_default();
            let cell = if ok + rej + fail == 0 {
                "·".to_string()
            } else {
                format!("{ok}/{rej}/{fail}")
            };
            print!("{cell:>13}");
        }
        println!();
    }
    let queued: Vec<String> = ctx
        .store
        .queued_counts()?
        .into_iter()
        .map(|(s, n)| format!("{s}: {n}"))
        .collect();
    println!(
        "\nFile d'attente : {}",
        if queued.is_empty() {
            "vide".into()
        } else {
            queued.join(", ")
        }
    );
    let st = ctx.catalog.stats()?;
    println!(
        "Catalogue v{} : {} recettes ({}), {} ingrédients dont {} à revoir.",
        st.version,
        st.recipes,
        st.by_source
            .iter()
            .map(|(s, n)| format!("{s} {n}"))
            .collect::<Vec<_>>()
            .join(", "),
        st.ingredients,
        st.ingredients_to_review
    );
    let errs = ctx.store.recent_errors(errors)?;
    if !errs.is_empty() {
        println!("\nDerniers rejets / échecs :");
        for (item, stage, status, err) in errs {
            let it = ctx.store.item(item)?;
            println!(
                "  [{status:<8}] {stage:<9} {}:{} — {}",
                it.source_name,
                it.external_id,
                popote_llm::truncate(&err, 110)
            );
        }
    }
    Ok(())
}

fn list(ctx: &Context, limit: usize) -> Result<()> {
    for r in ctx.catalog.list(limit)? {
        println!(
            "{:<45} {:<12} {:<24} q={:.2}",
            r.id,
            r.course.unwrap_or_default(),
            r.source,
            r.quality
        );
    }
    Ok(())
}

fn show(ctx: &Context, id: &str, trace: bool) -> Result<()> {
    let Some(r) = ctx.catalog.recipe(id)? else {
        bail!("recette `{id}` introuvable (voir `popote list` ou `popote search`)");
    };
    println!("━━━ {} ━━━  ({})\n", r.title, r.id);
    println!("{}", r.cook.trim_end());
    println!("\n── Ingrédients indexés ──");
    for (iid, name, q, unit, pantry) in &r.ingredients {
        let qty = match (q, unit) {
            (Some(q), Some(u)) => format!("{} {u}", popote_core::cook::fmt_num(*q)),
            (Some(q), None) => popote_core::cook::fmt_num(*q),
            _ => String::new(),
        };
        println!(
            "  {:<28} {:<12} {}{}",
            name,
            qty,
            iid,
            if *pantry { "  (placard)" } else { "" }
        );
    }
    println!(
        "\nSource : {} — {}",
        r.source,
        r.source_url.as_deref().unwrap_or("-")
    );
    println!("Licence : {} — qualité {:.2}", r.license, r.quality);
    if trace {
        let (source, external) = r.item_key.split_once(':').unwrap_or((&r.item_key, ""));
        if let Some(item) = ctx.store.find_item(source, external)? {
            println!("\n── Historique du pipeline (item {}) ──", item.id);
            for a in ctx.store.history(item.id)? {
                println!(
                    "  {:<10} {:<40} {:<8} {:>6} ms  essais {}{}",
                    a.stage,
                    a.stage_version,
                    a.status,
                    a.duration_ms,
                    a.attempts,
                    a.error.map(|e| format!("  — {e}")).unwrap_or_default()
                );
            }
        }
    }
    Ok(())
}

fn search(ctx: &Context, q: &str, limit: usize) -> Result<()> {
    let found = ctx.catalog.search(q, limit)?;
    if found.is_empty() {
        println!("Aucun résultat pour « {q} ».");
    }
    for r in found {
        println!(
            "{:<45} {:<12} {}",
            r.id,
            r.course.unwrap_or_default(),
            r.title
        );
    }
    Ok(())
}

fn dice(
    ctx: &Context,
    wanted: &[String],
    seed: Option<u64>,
    pool: usize,
    explain: bool,
) -> Result<()> {
    if wanted.is_empty() {
        bail!("indique au moins un ingrédient, ex. `popote roll oeufs jambon`");
    }
    let mut have = BTreeSet::new();
    let mut groups = Vec::new();
    for w in wanted {
        let family = ctx.catalog.lookup_family(&w.replace(['-', '_'], " "))?;
        if family.is_empty() {
            eprintln!("(ingrédient inconnu ignoré : {w})");
            continue;
        }
        have.extend(family.iter().cloned());
        groups.push(family.into_iter().collect::<BTreeSet<_>>());
    }
    if have.is_empty() {
        bail!("aucun ingrédient reconnu");
    }
    let pantry = ctx.catalog.pantry()?;
    let candidates = ctx.catalog.candidates(&have)?;
    let req = RollRequest {
        have: have.clone(),
        groups,
        pantry,
        seed,
        pool,
    };
    let ranked = popote_core::roll::rank(&candidates, &req);
    if explain {
        let on_dice = popote_core::roll::faces(&ranked, pool).len();
        println!(
            "Classement (ingrédients demandés utilisés / {} ; les {on_dice} premiers sont sur le dé) :",
            req.groups.len()
        );
        for (i, s) in ranked.iter().take(pool.max(10)).enumerate() {
            println!(
                "  {:>2}. {:<45} {}/{}  score {:>5.2}  ✔ {:<3} 🛒 {}",
                i + 1,
                popote_llm::truncate(&s.title, 44),
                s.groups_used,
                req.groups.len(),
                s.score,
                s.matched.len(),
                s.missing.len()
            );
        }
        println!();
    }
    let Some(pick) = roll(&candidates, &req) else {
        println!(
            "🎲 Aucune recette avec {}… essaie autre chose !",
            wanted.join(", ")
        );
        return Ok(());
    };
    println!(
        "🎲 {} recettes possibles avec {} — le dé a choisi :\n",
        ranked.len(),
        wanted.join(", ")
    );
    println!("   ★ {}  ({})", pick.title, pick.recipe_id);
    let names = |ids: &[String]| -> Result<String> {
        Ok(ids
            .iter()
            .map(|i| ctx.catalog.ingredient_name(i))
            .collect::<Result<Vec<_>>>()?
            .join(", "))
    };
    println!("     ✔ tu as : {}", names(&pick.matched)?);
    if pick.missing.is_empty() {
        println!("     ✔ rien à acheter (hors placard) !");
    } else {
        println!("     🛒 à acheter : {}", names(&pick.missing)?);
    }
    let others: Vec<String> = popote_core::roll::faces(&ranked, pool)
        .iter()
        .filter(|s| s.recipe_id != pick.recipe_id)
        .take(3)
        .map(|s| format!("{} (manque {})", s.title, s.missing.len()))
        .collect();
    if !others.is_empty() {
        println!("\n   Autres faces du dé : {}", others.join(" · "));
    }
    println!("\n   → popote show {}", pick.recipe_id);
    Ok(())
}

async fn ingredients(
    ctx: &Context,
    action: Option<IngredientCmd>,
    review: bool,
    limit: usize,
) -> Result<()> {
    match action {
        Some(IngredientCmd::Merge { from, into }) => {
            ctx.catalog.merge_ingredient(&from, &into)?;
            println!("`{from}` fusionné dans `{into}`.");
        }
        Some(IngredientCmd::Classify { limit, batch }) => {
            let r = popote_pipeline::classify::classify_ingredients(ctx, limit, batch).await?;
            println!(
                "{} ingrédients classés, dont {} rattachés à un parent ({} parents créés), {} ignorés.",
                r.classified, r.with_parent, r.parents_created, r.skipped
            );
        }
        Some(IngredientCmd::Rebuild) => {
            let removed = ctx.catalog.reset_auto_ingredients()?;
            let version = ctx.stage("resolve")?.version();
            let n = ctx.store.requeue_outdated(
                "resolve",
                Some("render"),
                &version,
                &["ok", "rejected", "failed"],
                None,
            )?;
            println!(
                "{removed} ingrédients automatiques oubliés, {n} recettes remises en file. Lancer `popote run -l 0`."
            );
        }
        Some(IngredientCmd::Prune) => {
            let n = ctx.catalog.prune_orphans()?;
            println!("{n} ingrédients orphelins supprimés.");
        }
        Some(IngredientCmd::Set {
            id,
            category,
            parent,
            root,
        }) => {
            if !popote_pipeline::classify::CATEGORIES.contains(&category.as_str()) {
                bail!(
                    "catégorie inconnue `{category}` ; possibles : {}",
                    popote_pipeline::classify::CATEGORIES.join(", ")
                );
            }
            if parent.is_none() && !root {
                bail!("préciser --parent <id> ou --root");
            }
            ctx.catalog
                .set_reviewed_classification(&id, &category, parent.as_deref())?;
            println!(
                "`{id}` : {category}{}, vérifié.",
                parent.map(|p| format!(" → {p}")).unwrap_or_default()
            );
        }
        Some(IngredientCmd::Ok { id }) => {
            ctx.catalog.mark_reviewed(&id)?;
            println!("`{id}` vérifié.");
        }
        None => {
            println!(
                "{:<30} {:<26} {:<16} {:<18} {:>8}",
                "ID", "NOM", "CATÉGORIE", "PARENT", "RECETTES"
            );
            for i in ctx.catalog.ingredients(review, limit)? {
                let flag = match (i.is_pantry, i.needs_review) {
                    (true, _) => "placard",
                    (_, true) => "à revoir",
                    _ => "",
                };
                println!(
                    "{:<30} {:<26} {:<16} {:<18} {:>8}  {flag}",
                    popote_llm::truncate(&i.id, 29),
                    popote_llm::truncate(&i.name, 25),
                    i.category.as_deref().unwrap_or("-"),
                    i.parent_id.as_deref().unwrap_or("-"),
                    i.recipes
                );
            }
        }
    }
    Ok(())
}
