// Token spellings are persisted in configuration and session metadata.

#[test]
fn attention_status_token_contract() {
    use zellij_utils::attention::AttentionStatus;
    for (value, token) in [
        (AttentionStatus::NeedsYou, "needs_you"),
        (AttentionStatus::Failed, "failed"),
        (AttentionStatus::Done, "done"),
        (AttentionStatus::Quiet, "quiet"),
        (AttentionStatus::NewOutput, "new_output"),
        (AttentionStatus::Working, "working"),
        (AttentionStatus::Idle, "idle"),
    ] {
        assert_eq!(value.as_str(), token);
        assert_eq!(AttentionStatus::parse(token), Some(value));
        assert_eq!(AttentionStatus::parse(&token.to_uppercase()), None);
        assert_eq!(AttentionStatus::parse(&format!(" {token}")), None);
        assert_eq!(AttentionStatus::parse(&format!("{token} ")), None);
    }
    assert_eq!(AttentionStatus::parse(""), None);
    assert_eq!(AttentionStatus::parse("not_a_token"), None);
}

#[test]
fn attention_source_token_contract() {
    use zellij_utils::attention::AttentionSource;
    for (value, token) in [
        (AttentionSource::ProgramStatus, "program_status"),
        (AttentionSource::Notification, "notification"),
        (AttentionSource::Bell, "bell"),
        (AttentionSource::CommandPane, "command_pane"),
        (AttentionSource::ShellCommand, "shell_command"),
        (AttentionSource::ForegroundProcess, "foreground_process"),
        (AttentionSource::IdleRule, "idle_rule"),
        (AttentionSource::Watch, "watch"),
        (AttentionSource::UnseenOutput, "unseen_output"),
    ] {
        assert_eq!(value.as_str(), token);
        assert_eq!(AttentionSource::parse(token), Some(value));
        assert_eq!(AttentionSource::parse(&token.to_uppercase()), None);
        assert_eq!(AttentionSource::parse(&format!(" {token}")), None);
        assert_eq!(AttentionSource::parse(&format!("{token} ")), None);
    }
    assert_eq!(AttentionSource::parse(""), None);
    assert_eq!(AttentionSource::parse("not_a_token"), None);
}

#[test]
fn blocked_kind_token_contract() {
    use zellij_utils::attention::BlockedKind;
    for (value, token) in [
        (BlockedKind::Permission, "permission"),
        (BlockedKind::Question, "question"),
        (BlockedKind::Auth, "auth"),
    ] {
        assert_eq!(value.as_str(), token);
        assert_eq!(BlockedKind::parse(token), Some(value));
        assert_eq!(BlockedKind::parse(&token.to_uppercase()), None);
        assert_eq!(BlockedKind::parse(&format!(" {token}")), None);
        assert_eq!(BlockedKind::parse(&format!("{token} ")), None);
    }
    assert_eq!(BlockedKind::parse(""), None);
    assert_eq!(BlockedKind::parse("not_a_token"), None);
}

#[test]
fn program_state_token_contract() {
    use zellij_utils::attention::ProgramState;
    for (value, token) in [
        (ProgramState::Idle, "idle"),
        (ProgramState::Working, "working"),
        (ProgramState::Done, "done"),
        (ProgramState::Blocked, "blocked"),
        (ProgramState::Error, "error"),
    ] {
        assert_eq!(value.as_str(), token);
        assert_eq!(ProgramState::parse(token), Some(value));
        assert_eq!(ProgramState::parse(&token.to_uppercase()), None);
        assert_eq!(ProgramState::parse(&format!(" {token}")), None);
        assert_eq!(ProgramState::parse(&format!("{token} ")), None);
    }
    assert_eq!(ProgramState::parse(""), None);
    assert_eq!(ProgramState::parse("not_a_token"), None);
}

#[test]
fn command_text_source_token_contract() {
    use zellij_utils::attention::CommandTextSource;
    for (value, token) in [
        (CommandTextSource::Shell, "shell"),
        (CommandTextSource::Screen, "screen"),
        (CommandTextSource::Process, "process"),
    ] {
        assert_eq!(value.as_str(), token);
        assert_eq!(CommandTextSource::parse(token), Some(value));
        assert_eq!(CommandTextSource::parse(&token.to_uppercase()), None);
        assert_eq!(CommandTextSource::parse(&format!(" {token}")), None);
        assert_eq!(CommandTextSource::parse(&format!("{token} ")), None);
    }
    assert_eq!(CommandTextSource::parse(""), None);
    assert_eq!(CommandTextSource::parse("not_a_token"), None);
}

#[test]
fn command_result_token_contract() {
    use zellij_utils::attention::CommandResult;
    for (value, token) in [
        (CommandResult::Succeeded, "succeeded"),
        (CommandResult::Failed, "failed"),
        (CommandResult::Unknown, "unknown"),
    ] {
        assert_eq!(value.as_str(), token);
        assert_eq!(CommandResult::parse(token), Some(value));
        assert_eq!(CommandResult::parse(&token.to_uppercase()), None);
        assert_eq!(CommandResult::parse(&format!(" {token}")), None);
        assert_eq!(CommandResult::parse(&format!("{token} ")), None);
    }
    assert_eq!(CommandResult::parse(""), None);
    assert_eq!(CommandResult::parse("not_a_token"), None);
}

#[test]
fn command_phase_token_contract() {
    use zellij_utils::attention::CommandPhase;
    for (value, token) in [
        (CommandPhase::Unknown, "unknown"),
        (CommandPhase::AtPrompt, "at_prompt"),
        (CommandPhase::Typing, "typing"),
        (CommandPhase::Running, "running"),
        (CommandPhase::Finished, "finished"),
    ] {
        assert_eq!(value.as_str(), token);
        assert_eq!(CommandPhase::parse(token), Some(value));
        assert_eq!(CommandPhase::parse(&token.to_uppercase()), None);
        assert_eq!(CommandPhase::parse(&format!(" {token}")), None);
        assert_eq!(CommandPhase::parse(&format!("{token} ")), None);
    }
    assert_eq!(CommandPhase::parse(""), None);
    assert_eq!(CommandPhase::parse("not_a_token"), None);
}

#[test]
fn cwd_source_token_contract() {
    use zellij_utils::attention::CwdSource;
    for (value, token) in [
        (CwdSource::Osc7, "osc7"),
        (CwdSource::KittyShellCwd, "kitty_shell_cwd"),
        (CwdSource::ConEmu, "conemu"),
        (CwdSource::ITerm2, "iterm2"),
        (CwdSource::Vscode, "vscode"),
        (CwdSource::Poll, "poll"),
    ] {
        assert_eq!(value.as_str(), token);
        assert_eq!(CwdSource::parse(token), Some(value));
        assert_eq!(CwdSource::parse(&token.to_uppercase()), None);
        assert_eq!(CwdSource::parse(&format!(" {token}")), None);
        assert_eq!(CwdSource::parse(&format!("{token} ")), None);
    }
    assert_eq!(CwdSource::parse(""), None);
    assert_eq!(CwdSource::parse("not_a_token"), None);
}

#[test]
fn mute_scope_token_contract() {
    use zellij_utils::attention::MuteScope;
    for (value, token) in [
        (MuteScope::Pane, "pane"),
        (MuteScope::Tab, "tab"),
        (MuteScope::Session, "session"),
    ] {
        assert_eq!(value.as_str(), token);
        assert_eq!(MuteScope::parse(token), Some(value));
        assert_eq!(MuteScope::parse(&token.to_uppercase()), None);
        assert_eq!(MuteScope::parse(&format!(" {token}")), None);
        assert_eq!(MuteScope::parse(&format!("{token} ")), None);
    }
    assert_eq!(MuteScope::parse(""), None);
    assert_eq!(MuteScope::parse("not_a_token"), None);
}

#[test]
fn preview_anchor_token_contract() {
    use zellij_utils::data::PreviewAnchor;
    for (value, token) in [
        (PreviewAnchor::Bottom, "bottom"),
        (PreviewAnchor::LastCommandOutput, "last_command_output"),
        (PreviewAnchor::NewOutputStart, "new_output_start"),
    ] {
        assert_eq!(value.as_str(), token);
        assert_eq!(PreviewAnchor::parse(token), Some(value));
        assert_eq!(PreviewAnchor::parse(&token.to_uppercase()), None);
        assert_eq!(PreviewAnchor::parse(&format!(" {token}")), None);
        assert_eq!(PreviewAnchor::parse(&format!("{token} ")), None);
    }
    assert_eq!(PreviewAnchor::parse(""), None);
    assert_eq!(PreviewAnchor::parse("not_a_token"), None);
}

#[test]
fn idle_rule_scope_token_contract() {
    use zellij_utils::input::attention::IdleRuleScope;
    for (value, token) in [
        (IdleRuleScope::All, "all"),
        (IdleRuleScope::Watched, "watched"),
    ] {
        assert_eq!(value.as_str(), token);
        assert_eq!(IdleRuleScope::parse(token), Some(value));
        assert_eq!(IdleRuleScope::parse(&token.to_uppercase()), None);
        assert_eq!(IdleRuleScope::parse(&format!(" {token}")), None);
        assert_eq!(IdleRuleScope::parse(&format!("{token} ")), None);
    }
    assert_eq!(IdleRuleScope::parse(""), None);
    assert_eq!(IdleRuleScope::parse("not_a_token"), None);
}

#[test]
fn startup_card_token_contract() {
    use zellij_utils::input::attention::StartupCard;
    for (value, token) in [
        (StartupCard::Attention, "attention"),
        (StartupCard::Always, "always"),
        (StartupCard::Never, "never"),
    ] {
        assert_eq!(value.as_str(), token);
        assert_eq!(StartupCard::parse(token), Some(value));
        assert_eq!(StartupCard::parse(&token.to_uppercase()), None);
        assert_eq!(StartupCard::parse(&format!(" {token}")), None);
        assert_eq!(StartupCard::parse(&format!("{token} ")), None);
    }
    assert_eq!(StartupCard::parse(""), None);
    assert_eq!(StartupCard::parse("not_a_token"), None);
}
