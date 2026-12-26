use super::*;

fn fake() -> Credential {
    Credential {
        username: "demo-user".into(),
        token: "temporary_test_string".into(),
    }
}

#[test]
fn credential_is_confined_to_the_input_pipe() {
    let root = tempfile::tempdir().unwrap();
    let conn = Connection {
        base: "https://127.0.0.1:12345/review.git".into(),
        root,
        resolve: None,
        credential: Some(fake()),
    };
    let login = conn.credential.as_ref().unwrap();
    login.validate().unwrap();
    let mut pipe = Vec::new();
    login.send(&mut pipe).unwrap();
    assert!(pipe.starts_with(b"user = \"") && pipe.ends_with(b"\"\n"));
    for post in [false, true] {
        let cmd = conn.command(post, 1000);
        let args: Vec<_> = cmd.get_args().map(|v| v.to_str().unwrap()).collect();
        assert_eq!(args.first(), Some(&"-q"));
        assert!(args.windows(2).any(|args| args == ["--config", "-"]));
        assert!(args.contains(&"--no-location") && args.contains(&"--no-netrc"));
        assert!(args.contains(&"--cacert") && !args.contains(&"--insecure"));
        for secret in [&login.username, &login.token] {
            assert!(!args.iter().any(|v| v.contains(secret)));
            assert!(!cmd
                .get_envs()
                .any(|(_, v)| v.is_some_and(|v| v.to_string_lossy().contains(secret))));
        }
    }
}

#[test]
fn config_and_line_injection_are_refused_before_transmission() {
    for invalid in [
        "",
        "a b",
        "one\nurl",
        "\r",
        "bad:field",
        "\"",
        "\\",
        "a\0b",
        "é",
    ] {
        let mut login = fake();
        login.token = invalid.to_owned();
        assert!(login.validate().is_err());
        let mut login = fake();
        login.username = invalid.to_owned();
        assert!(login.validate().is_err());
    }
    let mut login = fake();
    login.token = "a".repeat(1025);
    assert!(login.validate().is_err());
}

#[test]
fn normal_mode_rejects_private_and_special_use_ipv4() {
    for ip in [
        "0.0.0.0",
        "127.0.0.1",
        "10.0.0.1",
        "172.16.1.1",
        "100.66.2.3",
        "192.168.0.2",
        "169.254.169.254",
        "192.0.0.1",
        "198.19.1.1",
        "203.0.113.3",
        "224.0.0.1",
        "255.255.255.255",
    ] {
        assert!(!public_v4(ip.parse().unwrap()));
    }
}

#[test]
fn response_must_match_the_requested_phase_without_reflecting_server_text() {
    let body = b"payload\n200\napplication/x-git-upload-pack-advertisement";
    assert_eq!(body_length(body, false), Ok(7));
    assert!(body_length(body, true).is_err());
    for status in [301, 302, 303, 307, 308, 401, 403, 500] {
        let response = format!("server-text\n{status}\ntext/html");
        assert!(!body_length(response.as_bytes(), false)
            .unwrap_err()
            .contains("server-text"));
    }
}
