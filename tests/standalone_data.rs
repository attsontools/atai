use std::path::PathBuf;

use atai::{resolve_standalone_data_directory, DataDirectoryEnvironment};

#[test]
fn standalone_resolves_the_same_ai_service_root_as_at_tool() {
    let home = PathBuf::from("/Users/tester");
    let app_data = PathBuf::from("C:/Users/tester/AppData/Roaming");
    let xdg = PathBuf::from("/home/tester/.data");

    assert_eq!(
        resolve_standalone_data_directory(
            "macos",
            &DataDirectoryEnvironment {
                home: Some(home.clone()),
                ..Default::default()
            },
        )
        .unwrap(),
        home.join("Library/Application Support/com.attson.attool/native-services/com.attson.ai")
    );
    assert_eq!(
        resolve_standalone_data_directory(
            "windows",
            &DataDirectoryEnvironment {
                app_data: Some(app_data.clone()),
                ..Default::default()
            },
        )
        .unwrap(),
        app_data.join("com.attson.attool/native-services/com.attson.ai")
    );
    assert_eq!(
        resolve_standalone_data_directory(
            "linux",
            &DataDirectoryEnvironment {
                xdg_data: Some(xdg.clone()),
                ..Default::default()
            },
        )
        .unwrap(),
        xdg.join("com.attson.attool/native-services/com.attson.ai")
    );
}
