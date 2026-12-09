//! Profile photos against a fake Google (userinfo and an image host on one origin) and an
//! in-memory cache. Which photos Google really serves is not tested here.

use super::*;
use crate::sync::tests::{
    fake::{Fake, Reply, serve_replies},
    now, refresh_token, store, syncer,
};
use brief_google::test_png;
use serde_json::json;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

/// What the fake userinfo says.
#[derive(Clone)]
enum Userinfo {
    /// A photo named `name` on the fake image host.
    Picture(&'static str),
    NoPicture,
    /// An answer for a different account.
    OtherAccount,
    /// A picture on a host that is not a Google image host.
    Foreign,
    Failing,
}

/// `/token`, `/userinfo` and `/photo/<name>=s128-c` on one origin.
struct Host {
    fake: Fake,
    userinfo: Arc<Mutex<Userinfo>>,
    /// While false the image host answers 500.
    serving: Arc<AtomicBool>,
    /// The scope the token endpoint reports; none when it says nothing.
    token_scope: Arc<Mutex<Option<String>>>,
}

/// The bytes the fake serves for the photo `name`: a valid 128 px PNG header, then the name.
fn image(name: &str) -> Vec<u8> {
    let mut bytes = test_png(128, 128);
    bytes.extend(name.as_bytes());

    bytes
}

fn host() -> Host {
    let userinfo = Arc::new(Mutex::new(Userinfo::NoPicture));
    let serving = Arc::new(AtomicBool::new(true));
    let token_scope = Arc::new(Mutex::new(None));
    let origin: Arc<Mutex<String>> = Arc::default();
    let (answer, serve, scope, own_origin) = (
        userinfo.clone(),
        serving.clone(),
        token_scope.clone(),
        origin.clone(),
    );
    let fake = serve_replies(move |request| match request.path.as_str() {
        "/token" => {
            let mut reply = json!({"access_token": format!("access-{}", request.param("refresh_token").unwrap()), "expires_in": 3600});
            if let Some(scope) = scope.lock().unwrap().as_ref() {
                reply["scope"] = json!(scope);
            }

            Reply::Json(200, reply)
        }
        "/userinfo" => {
            let origin = own_origin.lock().unwrap().clone();
            match answer.lock().unwrap().clone() {
                Userinfo::Picture(name) => Reply::Json(
                    200,
                    json!({"sub": "a", "picture": format!("{origin}/photo/{name}=s96-c")}),
                ),
                Userinfo::NoPicture => Reply::Json(200, json!({"sub": "a"})),
                Userinfo::OtherAccount => Reply::Json(
                    200,
                    json!({"sub": "someone-else", "picture": format!("{origin}/photo/x")}),
                ),
                Userinfo::Foreign => Reply::Json(
                    200,
                    json!({"sub": "a", "picture": "https://example.com/p.png"}),
                ),
                Userinfo::Failing => Reply::Json(500, json!({})),
            }
        }
        path if path.starts_with("/photo/") && serve.load(Ordering::SeqCst) => {
            let name = path["/photo/".len()..].split('=').next().unwrap();

            Reply::Image(200, image(name))
        }
        path if path.starts_with("/photo/") => Reply::Json(500, json!({})),
        _ => Reply::Json(404, json!({})),
    });
    *origin.lock().unwrap() = fake.origin.clone();

    Host {
        fake,
        userinfo,
        serving,
        token_scope,
    }
}

impl Host {
    /// The picture URL as an account stores it (with the `=s96-c` Google puts on it).
    fn url(&self, name: &str) -> String {
        format!("{}/photo/{name}=s96-c", self.fake.origin)
    }

    fn says(&self, userinfo: Userinfo) {
        *self.userinfo.lock().unwrap() = userinfo;
    }

    fn photo_requests(&self, name: &str) -> usize {
        self.fake.queries(&format!("/photo/{name}=s128-c")).len()
    }

    fn userinfo_requests(&self) -> usize {
        self.fake.queries("/userinfo").len()
    }
}

fn account(store: &Store, account_id: &str, picture: &str) {
    store
        .upsert_account(&Account {
            account_id: account_id.into(),
            email: format!("{account_id}@example.com"),
            name: account_id.into(),
            picture: picture.into(),
        })
        .unwrap();
}

fn stored_image(store: &Store) -> Option<Vec<u8>> {
    store.avatar_image("a").unwrap().map(|(_, image)| image)
}

fn picture_of(store: &Store, account_id: &str) -> String {
    store
        .accounts()
        .unwrap()
        .into_iter()
        .find(|account| account.account_id == account_id)
        .unwrap()
        .picture
}

fn refresh(syncer: &mut Syncer, store: &Store, at: DateTime<Utc>) -> bool {
    syncer.refresh_avatars(store, at, refresh_token).unwrap()
}

#[test]
fn a_stored_picture_url_is_downloaded_once_at_the_wanted_size_and_without_a_token() {
    let host = host();
    let (mut syncer, store) = (syncer(&host.fake), store(&[]));
    account(&store, "a", &host.url("abc"));

    assert!(refresh(&mut syncer, &store, now()));

    assert_eq!(stored_image(&store), Some(image("abc")));
    let status = store.avatar_status("a").unwrap().unwrap();
    assert_eq!(status.source_url, host.url("abc"));
    assert!(status.has_image);
    assert_eq!(host.photo_requests("abc"), 1);
    assert_eq!(host.fake.authorizations("/photo/abc=s128-c"), [""]);
    assert!(
        host.userinfo_requests() == 0 && host.fake.queries("/token").is_empty(),
        "a known URL needs no userinfo call and no access token"
    );

    // Within a day nothing changes and nobody is asked.
    assert!(!refresh(&mut syncer, &store, now() + Duration::hours(5)));
    assert_eq!(host.photo_requests("abc"), 1);
    assert_eq!(host.userinfo_requests(), 0);
}

#[test]
fn an_account_saved_without_a_url_asks_userinfo_once_then_downloads_on_the_next_call() {
    let host = host();
    host.says(Userinfo::Picture("fresh"));
    let (mut syncer, store) = (syncer(&host.fake), store(&["a"]));
    assert_eq!(picture_of(&store, "a"), "");

    // One request per call: userinfo first, with the account's own access token.
    assert!(!refresh(&mut syncer, &store, now()));
    assert_eq!(host.userinfo_requests(), 1);
    assert_eq!(
        host.fake.authorizations("/userinfo"),
        ["Bearer access-refresh-a"]
    );
    assert_eq!(picture_of(&store, "a"), host.url("fresh"));
    assert_eq!(host.photo_requests("fresh"), 0);

    assert!(refresh(&mut syncer, &store, now() + Duration::seconds(60)));
    assert_eq!(stored_image(&store), Some(image("fresh")));

    refresh(&mut syncer, &store, now() + Duration::hours(2));
    assert_eq!(
        host.userinfo_requests(),
        1,
        "not asked again within the day"
    );
}

#[test]
fn an_account_without_a_picture_is_remembered_and_asked_again_only_after_a_day() {
    let host = host();
    let (mut syncer, store) = (syncer(&host.fake), store(&["a"]));

    assert!(!refresh(&mut syncer, &store, now()));
    assert!(!refresh(&mut syncer, &store, now() + Duration::hours(23)));
    assert_eq!(host.userinfo_requests(), 1);
    assert_eq!(stored_image(&store), None);
    assert_eq!(store.avatar_status("a").unwrap().unwrap().source_url, "");

    host.says(Userinfo::Picture("later"));
    assert!(!refresh(&mut syncer, &store, now() + Duration::hours(25)));
    assert_eq!(host.userinfo_requests(), 2);
    assert!(refresh(&mut syncer, &store, now() + Duration::hours(26)));
    assert_eq!(stored_image(&store), Some(image("later")));
}

#[test]
fn a_photo_is_confirmed_daily_and_a_changed_one_replaces_the_old() {
    let host = host();
    let (mut syncer, store) = (syncer(&host.fake), store(&[]));
    account(&store, "a", &host.url("old"));
    refresh(&mut syncer, &store, now());

    // A day later userinfo still names the same photo: confirmed, not downloaded again.
    host.says(Userinfo::Picture("old"));
    assert!(!refresh(&mut syncer, &store, now() + Duration::hours(25)));
    assert_eq!(host.userinfo_requests(), 1);
    assert_eq!(host.photo_requests("old"), 1);
    assert!(!refresh(&mut syncer, &store, now() + Duration::hours(26)));
    assert_eq!(host.userinfo_requests(), 1, "confirmed: a new day starts");

    // Two days on it names another photo: saved, then downloaded by the next call.
    host.says(Userinfo::Picture("new"));
    assert!(!refresh(&mut syncer, &store, now() + Duration::hours(52)));
    assert_eq!(picture_of(&store, "a"), host.url("new"));
    assert_eq!(stored_image(&store), Some(image("old")));
    assert!(refresh(&mut syncer, &store, now() + Duration::hours(53)));
    assert_eq!(stored_image(&store), Some(image("new")));
}

#[test]
fn a_photo_removed_in_the_google_account_goes_away_at_the_next_daily_check() {
    let host = host();
    let (mut syncer, store) = (syncer(&host.fake), store(&[]));
    account(&store, "a", &host.url("abc"));
    refresh(&mut syncer, &store, now());
    host.says(Userinfo::NoPicture);

    assert!(
        refresh(&mut syncer, &store, now() + Duration::hours(25)),
        "the snapshot must be published again"
    );

    assert_eq!(stored_image(&store), None);
    assert_eq!(picture_of(&store, "a"), "");
}

#[test]
fn a_sign_in_that_reports_no_picture_drops_the_stored_photo_without_any_request() {
    let host = host();
    let (mut syncer, store) = (syncer(&host.fake), store(&[]));
    account(&store, "a", &host.url("abc"));
    refresh(&mut syncer, &store, now());
    let requests = host.fake.requests.lock().unwrap().len();

    // What a sign-in does when userinfo really says there is none.
    account(&store, "a", "");
    assert!(refresh(&mut syncer, &store, now() + Duration::minutes(1)));

    assert_eq!(stored_image(&store), None);
    assert_eq!(host.fake.requests.lock().unwrap().len(), requests);
}

#[test]
fn a_sign_in_that_could_not_say_keeps_the_stored_picture() {
    let store = store(&[]);
    account(&store, "a", "https://lh3.googleusercontent.com/a/abc");

    store
        .upsert_account_keeping_picture(&Account {
            account_id: "a".into(),
            email: "new@example.com".into(),
            name: "New".into(),
            picture: String::new(),
        })
        .unwrap();

    let stored = store.accounts().unwrap().remove(0);
    assert_eq!(stored.picture, "https://lh3.googleusercontent.com/a/abc");
    assert_eq!(stored.email, "new@example.com");
}

#[test]
fn failures_back_off_for_an_hour_then_four_then_a_day_and_a_new_url_ends_the_wait() {
    let host = host();
    host.serving.store(false, Ordering::SeqCst);
    let (mut syncer, store) = (syncer(&host.fake), store(&[]));
    account(&store, "a", &host.url("abc"));

    assert!(!refresh(&mut syncer, &store, now()));
    assert_eq!(store.avatar_status("a").unwrap(), None);
    assert_eq!(host.photo_requests("abc"), 1);

    // Inside the first hour: no request.
    refresh(&mut syncer, &store, now() + Duration::minutes(59));
    assert_eq!(host.photo_requests("abc"), 1);
    // After it: one more, which fails and waits four hours.
    refresh(&mut syncer, &store, now() + Duration::minutes(61));
    assert_eq!(host.photo_requests("abc"), 2);
    refresh(&mut syncer, &store, now() + Duration::hours(4));
    assert_eq!(host.photo_requests("abc"), 2);
    refresh(
        &mut syncer,
        &store,
        now() + Duration::hours(5) + Duration::minutes(2),
    );
    assert_eq!(host.photo_requests("abc"), 3);
    // The third failure waits a day.
    refresh(&mut syncer, &store, now() + Duration::hours(28));
    assert_eq!(host.photo_requests("abc"), 3);
    refresh(&mut syncer, &store, now() + Duration::hours(30));
    assert_eq!(host.photo_requests("abc"), 4);

    // A different picture URL (a reconnect) is tried at once, and works.
    host.serving.store(true, Ordering::SeqCst);
    account(&store, "a", &host.url("other"));
    assert!(refresh(&mut syncer, &store, now() + Duration::hours(31)));
    assert_eq!(stored_image(&store), Some(image("other")));
}

#[test]
fn a_download_that_failed_leaves_no_picture_and_works_once_the_wait_is_over() {
    let host = host();
    host.serving.store(false, Ordering::SeqCst);
    let (mut syncer, store) = (syncer(&host.fake), store(&[]));
    account(&store, "a", &host.url("abc"));
    refresh(&mut syncer, &store, now());
    assert_eq!(stored_image(&store), None);

    host.serving.store(true, Ordering::SeqCst);
    assert!(!refresh(&mut syncer, &store, now() + Duration::minutes(30)));
    assert_eq!(stored_image(&store), None);

    assert!(refresh(&mut syncer, &store, now() + Duration::minutes(61)));
    assert_eq!(stored_image(&store), Some(image("abc")));
}

#[test]
fn userinfo_that_cannot_say_is_never_recorded_as_no_picture() {
    for (name, answer) in [
        ("another account", Userinfo::OtherAccount),
        ("another host", Userinfo::Foreign),
        ("a failed call", Userinfo::Failing),
    ] {
        let host = host();
        host.says(answer);
        let (mut syncer, store) = (syncer(&host.fake), store(&["a"]));

        refresh(&mut syncer, &store, now());

        assert_eq!(host.userinfo_requests(), 1, "{name}");
        assert_eq!(
            store.avatar_status("a").unwrap(),
            None,
            "{name}: nothing may be remembered as 'no picture'"
        );
        assert_eq!(picture_of(&store, "a"), "", "{name}");
    }
}

#[test]
fn without_the_profile_grant_userinfo_is_not_asked() {
    let host = host();
    *host.token_scope.lock().unwrap() =
        Some("https://www.googleapis.com/auth/calendar.events".into());
    let (mut syncer, store) = (syncer(&host.fake), store(&["a"]));

    refresh(&mut syncer, &store, now());

    assert_eq!(host.userinfo_requests(), 0);
    assert_eq!(store.avatar_status("a").unwrap(), None);
}

#[test]
fn each_call_makes_one_request_for_one_account() {
    let host = host();
    let (mut syncer, store) = (syncer(&host.fake), store(&[]));
    account(&store, "a", &host.url("one"));
    account(&store, "b", &host.url("two"));

    assert!(refresh(&mut syncer, &store, now()));
    assert_eq!(host.photo_requests("one") + host.photo_requests("two"), 1);

    assert!(refresh(&mut syncer, &store, now() + Duration::seconds(60)));
    assert_eq!(host.photo_requests("one"), 1);
    assert_eq!(host.photo_requests("two"), 1);
}

#[test]
fn a_body_that_is_not_a_picture_is_never_stored() {
    let fake = serve_replies(|_| Reply::Image(200, b"<html>sign in</html>".to_vec()));
    let (mut syncer, store) = (syncer(&fake), store(&[]));
    account(&store, "a", &format!("{}/photo/abc", fake.origin));

    assert!(!refresh(&mut syncer, &store, now()));

    assert_eq!(stored_image(&store), None);
}

#[test]
fn a_picture_outside_google_image_hosts_is_not_requested() {
    let host = host();
    let (mut syncer, store) = (syncer(&host.fake), store(&[]));
    account(&store, "a", "https://evil.example/a/abc");

    assert!(!refresh(&mut syncer, &store, now()));

    assert_eq!(stored_image(&store), None);
    assert!(host.fake.requests.lock().unwrap().is_empty());
}

#[test]
fn a_new_photo_that_cannot_be_fetched_keeps_the_old_one() {
    let host = host();
    let (mut syncer, store) = (syncer(&host.fake), store(&[]));
    account(&store, "a", &host.url("old"));
    refresh(&mut syncer, &store, now());

    host.serving.store(false, Ordering::SeqCst);
    account(&store, "a", &host.url("new"));
    assert!(!refresh(&mut syncer, &store, now() + Duration::minutes(1)));

    assert_eq!(stored_image(&store), Some(image("old")));
}

#[test]
fn an_account_without_a_credential_fails_quietly_and_the_others_still_get_their_photo() {
    let host = host();
    let (mut syncer, store) = (syncer(&host.fake), store(&["no-credential"]));
    account(&store, "b", &host.url("bee"));

    let changed = syncer
        .refresh_avatars(&store, now(), |account_id| {
            (account_id != "no-credential").then(|| format!("refresh-{account_id}"))
        })
        .unwrap();

    assert!(changed);
    assert!(store.avatar_image("b").unwrap().is_some());
    assert_eq!(store.avatar_status("no-credential").unwrap(), None);
}

#[test]
fn the_photo_survives_reopening_the_file_and_goes_with_its_account() {
    let directory =
        std::env::temp_dir().join(format!("calendar-sync-avatar-{}", uuid::Uuid::new_v4()));
    let picture = test_png(128, 128);
    {
        let store = Store::open(&directory).unwrap();
        account(&store, "a", "https://lh3.googleusercontent.com/a/abc");
        store
            .set_avatar(
                "a",
                "https://lh3.googleusercontent.com/a/abc",
                Some(&picture),
                now(),
            )
            .unwrap();
    }

    let reopened = Store::open(&directory).unwrap();
    assert_eq!(
        reopened.avatar_image("a").unwrap(),
        Some((
            "https://lh3.googleusercontent.com/a/abc".to_owned(),
            picture
        ))
    );
    assert_eq!(
        reopened.avatar_status("a").unwrap().unwrap().fetched_at,
        now()
    );

    reopened.remove_account("a").unwrap();
    assert_eq!(reopened.avatar_status("a").unwrap(), None);
    drop(reopened);
    std::fs::remove_dir_all(directory).unwrap();
}
