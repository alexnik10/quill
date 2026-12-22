//! Opening a folder tab (`load_folder_chats`, what a click on the tab calls)
//! is an error only when the page could not be sent (#1689).
use super::*;

#[test]
fn opening_a_folder_with_nothing_to_send_is_not_an_error() {
    let store = MemorySecretStore::new();
    let (dir, prepared) = prepared_tmp(&store);
    let sink = Arc::new(MemorySink::new());
    let dyn_sink: Arc<dyn DiagnosticSink> = sink.clone();
    let recorder = Arc::new(RecordingSender::new());
    let session = Session::new(AccountKey::primary(), dyn_sink.clone());
    let mut driver = ConnectDriver::new(session, recorder.clone(), test_credentials(), prepared);
    let seq = AtomicU64::new(0);
    seed_ready_alice(&mut driver, &seq, &dyn_sink);
    let pages = || {
        recorder
            .snapshot()
            .iter()
            .filter(|json| json.contains("chatListFolder"))
            .count()
    };
    let answer = |driver: &mut ConnectDriver<Arc<RecordingSender>>, code: Option<i32>| {
        let extra = driver
            .session
            .requests
            .pending_extra_for_folder(RequestPurpose::LoadFolderChats, 2)
            .expect("a page is out")
            .0;
        let json = match code {
            Some(code) => {
                format!(r#"{{"@type":"error","@extra":"{extra}","code":{code},"message":"x"}}"#)
            }
            None => format!(r#"{{"@type":"ok","@extra":"{extra}"}}"#),
        };
        driver
            .ingest(copy_and_parse(&json, &seq, &dyn_sink).unwrap())
            .unwrap();
    };

    assert!(driver.load_folder_chats(2).is_ok(), "the first open");
    assert_eq!(pages(), 1, "it asked for the folder");

    assert!(driver.load_folder_chats(2).is_ok(), "open while loading");
    assert_eq!(pages(), 1, "no second page while one is out");

    answer(&mut driver, Some(500));
    assert!(
        driver
            .session
            .chat_list
            .folder_paging_of(2)
            .retry()
            .is_some()
    );
    assert!(driver.load_folder_chats(2).is_ok(), "open while waiting");
    assert_eq!(pages(), 2, "opening asks again at once");

    answer(&mut driver, Some(404));
    assert!(driver.session.chat_list.folder_paging_of(2).is_exhausted());
    assert!(driver.load_folder_chats(2).is_ok(), "open a loaded folder");
    assert_eq!(pages(), 2, "a loaded folder asks for nothing");

    recorder.refuse_sends(true);
    assert!(
        driver.load_folder_chats(3).is_err(),
        "a page that could not be sent is still an error"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
