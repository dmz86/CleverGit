use cg_core::{HostingAccount, HostingProviderKind, WorkspaceConfig};
use eframe::egui;

use crate::app::CleverGitApp;
use crate::worker::JobOutput;

#[test]
fn oauth_relogin_updates_preferences_account_in_place_without_clone_wizard() {
    let mut cfg = WorkspaceConfig::default();
    cfg.hosting_accounts.push(HostingAccount {
        account_id: "stable-bb-1".to_string(),
        kind: HostingProviderKind::Bitbucket,
        provider_name: "Bitbucket".to_string(),
        host_url: "https://bitbucket.org".to_string(),
        username: "old@example.com".to_string(),
        token: "expired_tok".to_string(),
        refresh_token: String::new(),
        expires_at: None,
        verified: false,
        last_status: "401 Unauthorized".to_string(),
        use_for_git_https: false,
    });
    let mut app = CleverGitApp::new_for_test(cfg);
    assert!(!app.clone_wizard.show_clone_wizard);
    let ctx = egui::Context::default();

    let auto_fetch = app.handle_hosting_and_clone_output(
        &ctx,
        JobOutput::HostingOAuthCompleted {
            target_account_idx: Some(0),
            kind: HostingProviderKind::Bitbucket,
            host_url: "https://bitbucket.org".to_string(),
            token: "new_access_tok".to_string(),
            refresh_token: "new_refresh_tok".to_string(),
            expires_at: Some(9_999_999_999),
            username: "alice".to_string(),
            verified: true,
            status_message: "Connected as @alice (OAuth2 / SSO)".to_string(),
        },
    );
    assert!(!auto_fetch);
    assert_eq!(app.config.hosting_accounts.len(), 1);
    let acct = &app.config.hosting_accounts[0];
    assert!(acct.verified);
    assert_eq!(acct.username, "alice");
    assert_eq!(acct.token, "new_access_tok");
    assert_eq!(acct.refresh_token, "new_refresh_tok");
    assert_eq!(acct.expires_at, Some(9_999_999_999));
    assert!(
        !acct.use_for_git_https,
        "in-place re-login must preserve existing use_for_git_https preference"
    );
    assert!(!app.modals.toast_is_error);
}

#[test]
fn verify_account_persists_refreshed_token_in_place() {
    let mut cfg = WorkspaceConfig::default();
    cfg.hosting_accounts.push(HostingAccount {
        account_id: "stable-gl-1".to_string(),
        kind: HostingProviderKind::GitLab,
        provider_name: "GitLab".to_string(),
        host_url: "https://gitlab.com".to_string(),
        username: "old_user".to_string(),
        token: "stale_tok".to_string(),
        refresh_token: "old_ref".to_string(),
        expires_at: None,
        verified: false,
        last_status: "401 Unauthorized".to_string(),
        use_for_git_https: true,
    });
    let mut app = CleverGitApp::new_for_test(cfg);
    let ctx = egui::Context::default();

    let refreshed = HostingAccount {
        account_id: "stable-gl-1".to_string(),
        kind: HostingProviderKind::GitLab,
        provider_name: "GitLab".to_string(),
        host_url: "https://gitlab.com".to_string(),
        username: "marco".to_string(),
        token: "fresh_tok".to_string(),
        refresh_token: "fresh_ref".to_string(),
        expires_at: Some(8_888_888_888),
        verified: true,
        last_status: String::new(),
        use_for_git_https: true,
    };
    app.handle_hosting_and_clone_output(
        &ctx,
        JobOutput::HostingAccountVerified {
            account_idx: Some(0),
            verified: true,
            username: "marco".to_string(),
            status_message: "Connected to GitLab as @marco".to_string(),
            refreshed_account: Some(refreshed),
        },
    );

    let acct = &app.config.hosting_accounts[0];
    assert!(acct.verified);
    assert_eq!(acct.username, "marco");
    assert_eq!(acct.token, "fresh_tok");
    assert_eq!(acct.refresh_token, "fresh_ref");
    assert_eq!(acct.expires_at, Some(8_888_888_888));
    assert!(!app.modals.toast_is_error);
}

#[test]
fn oauth_second_account_on_same_host_appends_without_overwriting() {
    let mut cfg = WorkspaceConfig::default();
    cfg.hosting_accounts.push(HostingAccount {
        account_id: "gh-personal".to_string(),
        kind: HostingProviderKind::GitHub,
        provider_name: "GitHub".to_string(),
        host_url: "https://github.com".to_string(),
        username: "personal-user".to_string(),
        token: "tok_personal".to_string(),
        ..Default::default()
    });
    let mut app = CleverGitApp::new_for_test(cfg);
    let ctx = egui::Context::default();
    app.handle_hosting_and_clone_output(
        &ctx,
        JobOutput::HostingOAuthCompleted {
            target_account_idx: None,
            kind: HostingProviderKind::GitHub,
            host_url: "https://github.com".to_string(),
            token: "tok_work".to_string(),
            refresh_token: String::new(),
            expires_at: None,
            username: "work-user".to_string(),
            verified: true,
            status_message: "Connected as @work-user".to_string(),
        },
    );
    assert_eq!(app.config.hosting_accounts.len(), 2);
    assert_eq!(app.config.hosting_accounts[0].username, "personal-user");
    assert_eq!(app.config.hosting_accounts[0].token, "tok_personal");
    assert_eq!(app.config.hosting_accounts[1].username, "work-user");
    assert_eq!(app.config.hosting_accounts[1].token, "tok_work");
    assert!(!app.config.hosting_accounts[1].account_id.is_empty());
}
