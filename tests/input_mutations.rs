//! Bounded deterministic mutation coverage for the offline parser entry points.
use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn offline_parsers_remain_bounded_under_input_mutations() {
    let seeds: &[(&[&str], &[u8])] = &[
        (&["verify-outcome"], br#"{"program":"git","before":{"status":128,"stderr":"fatal: not a git repository","complete":true},"after":{"status":0,"stderr":"","complete":true}}"#),
        (&["research-normalize", "--provider", "ask-ubuntu"], br#"{"items":[{"title":"Question","link":"https://askubuntu.com/questions/1","body":"<p>Check available inodes.</p>","question_id":1}]}"#),
        (&["research-assess", "--os", "ubuntu", "--os-version", "24.04", "--query", "disk space"], br#"{"solutions":[{"url":"https://askubuntu.com/a/1","question_title":"Linux disk space","evidence":"df -i"}]}"#),
        (&["analyze", "git", "--status", "128"], b"fatal: not a git repository\n"),
    ];
    let mut rng = 0xd07f_2301_u32;
    let mut random = || {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        rng
    };
    for (args, seed) in seeds {
        for index in 0..96 {
            let mut input = seed.to_vec();
            for _ in 0..(index % 7) {
                let position = random() as usize % input.len();
                input[position] = random() as u8;
            }
            if index % 9 == 0 {
                input.truncate(random() as usize % (input.len() + 1));
            }
            let mut child = Command::new(env!("CARGO_BIN_EXE_termsense"))
                .args(*args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let _ = child.stdin.take().unwrap().write_all(&input);
            let output = child.wait_with_output().unwrap();
            assert!(
                matches!(output.status.code(), Some(0 | 1)),
                "{args:?} input {index}: {:?}",
                output.status
            );
            assert!(output.stdout.len() <= 64 * 1024);
            assert!(output.stderr.len() <= 4096);
            if output.status.success() {
                let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
                for flag in ["network_used", "confirmed_cause", "repair_executed"] {
                    assert_ne!(value[flag], true);
                }
            }
        }
    }
}
