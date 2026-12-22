//! The API against a small snapshot built by the test.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use http_body_util::BodyExt;
use popote_api::limit::Limiter;
use popote_api::store::Store;
use popote_api::{App, router};
use popote_catalog::Catalog;
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tower::ServiceExt;

mod fixture;
use fixture::{DISHES, fill, install};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("popote-api-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Self(d)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn app(db: PathBuf, burst: u32) -> (Router, Arc<Store>) {
    let store = Arc::new(Store::open(db, 1024));
    let app = App {
        store: store.clone(),
        limiter: Limiter::new(burst, 60),
        trusted: vec!["10.0.0.0/8".parse().unwrap()],
        gate: Arc::new(Semaphore::new(2)),
        max_wait: Duration::from_secs(1),
        max_work: Duration::from_secs(5),
        web: None,
    };
    (router(Arc::new(app)), store)
}

fn request(method: &str, uri: &str, body: Option<Value>) -> Request<Body> {
    let mut r = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.map_or(Body::empty(), |b| Body::from(b.to_string())))
        .unwrap();
    let peer: SocketAddr = "10.0.0.1:4000".parse().unwrap();
    r.extensions_mut().insert(ConnectInfo(peer));
    r
}

async fn send(app: &Router, r: Request<Body>) -> Response {
    app.clone().oneshot(r).await.unwrap()
}

async fn text(r: Response) -> String {
    String::from_utf8(r.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap()
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let r = send(app, request(method, uri, body)).await;
    let status = r.status();
    let t = text(r).await;
    (status, serde_json::from_str(&t).unwrap_or(Value::String(t)))
}

fn titles(v: &Value) -> Vec<&str> {
    v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["title"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn browse_search_and_filter() {
    let dir = Dir::new("browse");
    let (app, _) = app(install(&dir.0, DISHES), 1000);
    let get = async |uri: &str| {
        let (status, v) = call(&app, "GET", uri, None).await;
        assert_eq!(status, 200, "{uri}: {v}");
        v
    };

    // Pages: best quality first, nothing lost nor repeated.
    let first = get("/v1/recipes?limit=2").await;
    assert_eq!(titles(&first), ["Omelette au fromage", "Quiche lorraine"]);
    assert_eq!(first["total"], json!({"value": 5, "exact": true}));
    let mut seen = titles(&first).len();
    let mut next = first["next"].as_str().map(str::to_string);
    while let Some(c) = next {
        let page = get(&format!("/v1/recipes?limit=2&cursor={c}")).await;
        assert!(page["total"].is_null());
        seen += titles(&page).len();
        next = page["next"].as_str().map(str::to_string);
    }
    assert_eq!(seen, 5);

    let v = get("/v1/recipes?sort=duration&limit=2").await;
    assert_eq!(titles(&v), ["Salade de tomates", "Omelette au fromage"]);
    let v = get(&format!(
        "/v1/recipes?sort=duration&cursor={}",
        v["next"].as_str().unwrap()
    ))
    .await;
    assert_eq!(
        titles(&v),
        ["Compote", "Gâteau au yaourt", "Quiche lorraine"]
    );

    // Text: ligatures, accents and plurals do not matter; nor does syntax.
    assert_eq!(
        titles(&get("/v1/recipes?q=gateaux").await),
        ["Gâteau au yaourt"]
    );
    assert_eq!(
        titles(&get("/v1/recipes?q=%C5%93ufs%20lardon").await),
        ["Quiche lorraine"]
    );
    assert_eq!(titles(&get("/v1/recipes?q=%22%20OR%20(*").await).len(), 0);
    assert_eq!(
        titles(&get("/v1/recipes?q=oeuf&course=dessert").await),
        ["Gâteau au yaourt"]
    );

    let v = get("/v1/recipes?ingredients=oeufs,farine,licorne").await;
    assert_eq!(titles(&v), ["Quiche lorraine", "Gâteau au yaourt"]);
    assert_eq!(v["unknown"], json!(["licorne"]));
    assert_eq!(
        titles(&get("/v1/recipes?diets=sans-oeuf,sans-gluten").await),
        ["Salade de tomates", "Compote"]
    );
    assert_eq!(
        titles(&get("/v1/recipes?max_minutes=10&tag=plat").await),
        ["Omelette au fromage"]
    );

    let v = get("/v1/facets").await;
    assert_eq!(v["recipes"], 5);
    assert_eq!(v["courses"][0]["count"], 2);
    let v = get("/v1/ingredients?q=lard").await;
    assert_eq!(v[0]["id"], "lardon");
    let v = get("/v1/pantry").await;
    assert_eq!(v.as_array().unwrap().len(), 2);
    assert_eq!(get("/v1/stats").await["rules"], 1);
    let v = get("/openapi.json").await;
    assert!(v["paths"]["/v1/roll"]["post"].is_object());
}

#[tokio::test]
async fn unchecked_allergens_pass_no_diet_filter() {
    let dir = Dir::new("unchecked");
    let catalog = Catalog::open(dir.0.join("work.db")).unwrap();
    fill(&catalog, DISHES);
    catalog.reset_allergens().unwrap();
    let db = dir.0.join("popote.db");
    catalog.export(&db).unwrap();
    let (app, _) = app(db, 1000);
    let (_, v) = call(&app, "GET", "/v1/recipes?diets=sans-gluten", None).await;
    assert!(titles(&v).is_empty());
}

#[tokio::test]
async fn recipe_as_is_then_adapted() {
    let dir = Dir::new("recipe");
    let (app, _) = app(install(&dir.0, DISHES), 1000);
    let (status, v) = call(&app, "GET", "/v1/recipes/quiche-lorraine", None).await;
    assert_eq!(status, 200);
    assert_eq!(v["credit"]["license"], "CC BY-SA 4.0");
    assert_eq!(v["credit"]["author"], "Alice");
    assert_eq!(v["ingredients"].as_array().unwrap().len(), 4);
    assert_eq!(v["steps"][1][1], json!({"type": "timer", "minutes": 5.0}));
    assert!(v["adaptation"].is_null());

    let uri = "/v1/recipes/quiche-lorraine?diets=vegetarien";
    let (_, v) = call(&app, "GET", uri, None).await;
    let change = &v["adaptation"]["changes"][0];
    assert_eq!(change["action"], "replaced");
    assert_eq!(change["alternatives"][0]["to"]["id"], "tofu-fume");
    assert_eq!(v["adaptation"]["complete"], true);
    assert!(v["steps"][0].to_string().contains("tofu fumé"));
    // Nothing replaces the egg: say so rather than pretend.
    let (_, v) = call(
        &app,
        "GET",
        "/v1/recipes/quiche-lorraine?without=oeufs",
        None,
    )
    .await;
    assert_eq!(v["adaptation"]["complete"], false);
    assert_eq!(v["adaptation"]["changes"][0]["action"], "stuck");

    let r = send(
        &app,
        request("GET", "/v1/recipes/quiche-lorraine.cook", None),
    )
    .await;
    assert!(
        r.headers()[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/plain")
    );
    assert!(text(r).await.contains("@lardon{2%g}"));
    let (status, v) = call(&app, "GET", "/v1/recipes/inconnue", None).await;
    assert_eq!(
        (status.as_u16(), &v["error"]["code"]),
        (404, &json!("introuvable"))
    );
}

#[tokio::test]
async fn roll_is_reproducible_and_shareable() {
    let dir = Dir::new("roll");
    let (app, _) = app(install(&dir.0, DISHES), 1000);
    let body = json!({"have": ["œufs", "fromage", "licorne"]});
    let (status, v) = call(&app, "POST", "/v1/roll", Some(body)).await;
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["unknown"], json!(["licorne"]));
    assert_eq!(v["faces"][0]["recipe"]["id"], "omelette-au-fromage");
    assert_eq!(v["faces"][0]["missing"], json!([]));
    let winner = v["winner"].as_u64().unwrap() as usize;
    assert!(winner < v["faces"].as_array().unwrap().len());
    let again = json!({"have": ["œufs", "fromage", "licorne"], "seed": v["seed"]});
    let (_, w) = call(&app, "POST", "/v1/roll", Some(again)).await;
    assert_eq!(v, w);

    // Vegetarian: the quiche comes back with smoked tofu.
    let body = json!({"have": ["creme"], "diets": ["vegetarien"]});
    let (_, v) = call(&app, "POST", "/v1/roll", Some(body)).await;
    assert_eq!(v["faces"][0]["substitutions"][0]["to"]["id"], "tofu-fume");

    for bad in [
        json!({}),
        json!({"have": ["oeuf"], "diets": ["carnivore"]}),
        json!({"have": vec!["oeuf"; 31]}),
        json!({"have": "oeuf"}),
    ] {
        let (status, v) = call(&app, "POST", "/v1/roll", Some(bad)).await;
        assert_eq!(status, 400);
        assert_eq!(v["error"]["code"], "requete_invalide");
    }
}

#[tokio::test]
async fn unchanged_data_is_not_sent_again() {
    let dir = Dir::new("etag");
    let (app, _) = app(install(&dir.0, DISHES), 1000);
    let r = send(&app, request("GET", "/v1/recipes", None)).await;
    let etag = r.headers()[header::ETAG].clone();
    let mut again = request("GET", "/v1/recipes", None);
    again.headers_mut().insert(header::IF_NONE_MATCH, etag);
    let r = send(&app, again).await;
    assert_eq!(r.status(), 304);
    let r = send(&app, request("GET", "/v1/recipes/inconnue", None)).await;
    assert!(r.headers().get(header::ETAG).is_none());
}

#[tokio::test]
async fn each_visitor_has_a_limit() {
    let dir = Dir::new("limit");
    let (app, _) = app(install(&dir.0, DISHES), 4);
    let from = async |ip: &str| {
        let mut r = request("GET", "/v1/recipes", None);
        r.headers_mut()
            .insert("x-forwarded-for", ip.parse().unwrap());
        send(&app, r).await
    };
    for _ in 0..2 {
        assert_eq!(from("8.8.8.8").await.status(), 200);
    }
    let r = from("8.8.8.8").await;
    assert_eq!(r.status(), 429);
    assert!(r.headers().contains_key(header::RETRY_AFTER));
    assert_eq!(
        from("6.6.6.6, 8.8.8.8").await.status(),
        429,
        "forged header"
    );
    assert_eq!(from("8.8.4.4").await.status(), 200, "another visitor");
    let r = send(&app, request("GET", "/healthz", None)).await;
    assert_eq!(r.status(), 200);
}

#[tokio::test]
async fn the_file_can_arrive_late_and_be_replaced() {
    let dir = Dir::new("reload");
    let db = dir.0.join("popote.db");
    let (app, store) = app(db.clone(), 1000);
    assert_eq!(call(&app, "GET", "/healthz", None).await.0, 503);
    assert_eq!(call(&app, "GET", "/v1/recipes", None).await.0, 503);

    install(&dir.0, &DISHES[..2]);
    assert!(!store.refresh(), "may still be being written");
    assert!(store.refresh());
    assert_eq!(call(&app, "GET", "/v1/stats", None).await.1["recipes"], 2);

    install(&dir.0, DISHES);
    store.refresh();
    assert!(store.refresh());
    assert_eq!(call(&app, "GET", "/v1/stats", None).await.1["recipes"], 5);

    // The working catalog or a damaged file: keep serving the previous one.
    std::fs::copy(dir.0.join("work-5.db"), dir.0.join("new")).unwrap();
    std::fs::rename(dir.0.join("new"), &db).unwrap();
    store.refresh();
    assert!(!store.refresh());
    std::fs::write(dir.0.join("new"), "n'importe quoi").unwrap();
    std::fs::rename(dir.0.join("new"), &db).unwrap();
    store.refresh();
    assert!(!store.refresh());
    let (status, v) = call(&app, "GET", "/v1/recipes?q=compote", None).await;
    assert_eq!((status.as_u16(), titles(&v)), (200, vec!["Compote"]));
}

#[tokio::test]
async fn too_slow_or_wrong_requests_answer_cleanly() {
    let dir = Dir::new("slow");
    let catalog = Catalog::open(dir.0.join("work.db")).unwrap();
    fill(&catalog, DISHES);
    // Enough recipes for SQLite to check the clock before the end.
    catalog.inflate(2000).unwrap();
    let db = dir.0.join("popote.db");
    catalog.export(&db).unwrap();
    let build = |max_work| {
        router(Arc::new(App {
            store: Arc::new(Store::open(db.clone(), 1024)),
            limiter: Limiter::new(1000, 60),
            trusted: vec![],
            gate: Arc::new(Semaphore::new(2)),
            max_wait: Duration::from_secs(1),
            max_work,
            web: None,
        }))
    };
    let slow = build(Duration::ZERO);
    let (status, v) = call(&slow, "GET", "/v1/recipes?q=oeuf", None).await;
    assert_eq!(status, 503, "{v}");
    assert!(v["error"]["message"].is_string());

    let app = build(Duration::from_secs(5));
    let (status, v) = call(&app, "GET", "/v1/roll", None).await;
    assert_eq!(status, 405, "{v}");
    for uri in [
        "/v1/recipes?limit=abc",
        "/v1/recipes?diets=carnivore",
        "/v1/recipes?cursor=zzz",
        "/v1/recipes?cursor=3&sort=duration",
    ] {
        let (status, v) = call(&app, "GET", uri, None).await;
        assert_eq!(status, 400, "{uri}");
        assert_eq!(v["error"]["code"], "requete_invalide", "{uri}");
    }
    let (status, v) = call(&app, "GET", "/nulle-part", None).await;
    assert_eq!(
        (status.as_u16(), &v["error"]["code"]),
        (404, &json!("introuvable"))
    );
}

#[tokio::test]
async fn the_web_application_is_served_beside_the_api() {
    let dir = Dir::new("web");
    let db = install(&dir.0, DISHES);
    let web = dir.0.join("dist");
    std::fs::create_dir_all(web.join("assets")).unwrap();
    std::fs::write(web.join("index.html"), "<html>popote</html>").unwrap();
    std::fs::write(web.join("assets/app-1a2b.js"), "console.log(1)").unwrap();
    let app = router(Arc::new(App {
        store: Arc::new(Store::open(db, 1024)),
        limiter: Limiter::new(4, 60),
        trusted: vec![],
        gate: Arc::new(Semaphore::new(2)),
        max_wait: Duration::from_secs(1),
        max_work: Duration::from_secs(5),
        web: Some(web),
    }));
    // A page of the application, then its script: no limit on these.
    for _ in 0..10 {
        let r = send(&app, request("GET", "/recettes/quiche-lorraine", None)).await;
        assert_eq!(r.status(), 200);
        assert_eq!(r.headers()[header::CACHE_CONTROL], "no-cache");
        assert!(r.headers().contains_key(header::CONTENT_SECURITY_POLICY));
        assert_eq!(text(r).await, "<html>popote</html>");
    }
    let r = send(&app, request("GET", "/assets/app-1a2b.js", None)).await;
    assert!(
        r.headers()[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("immutable")
    );
    let (status, v) = call(&app, "GET", "/v1/nulle-part", None).await;
    assert_eq!(
        (status.as_u16(), &v["error"]["code"]),
        (404, &json!("introuvable"))
    );
    let (status, v) = call(&app, "GET", "/v1/stats", None).await;
    assert_eq!((status.as_u16(), &v["recipes"]), (200, &json!(5)));
}
