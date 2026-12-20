//! Account commands (cb-auth): device-code login with `auth_status` events, accounts.json.

use crate::backend::Backend;
use crate::error::{ApiError, ApiResult};
use crate::util;
use cb_auth::{Account, AccountKind, AccountStore, Authenticator, CancelToken};
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

/// `Account` as the UI sees it. An MSA account with an expired Minecraft token but a
/// refresh token still counts as `ok` (it is refreshed before launch).
pub fn account_json(a: &Account) -> Value {
    let expired = a.is_expired() && a.msa_refresh_token.as_deref().is_none_or(str::is_empty);
    json!({
        "id": a.id.to_string(),
        "name": a.name,
        "uuid": a.id.hyphenated().to_string(),
        "kind": match a.kind { AccountKind::Msa => "msa", AccountKind::Offline => "offline" },
        "state": if expired { "expired" } else { "ok" },
        "expires": if a.kind == AccountKind::Msa { Some(util::iso(a.mc_expires)) } else { None },
        "skin_url": a.skin_url,
    })
}

fn accounts_json(s: &AccountStore) -> Value {
    json!({
        "active": s.active_id().map(|i| i.to_string()),
        "accounts": s.accounts().iter().map(account_json).collect::<Vec<_>>(),
    })
}

fn parse_id(id: &str) -> ApiResult<Uuid> {
    Uuid::parse_str(id).map_err(|_| ApiError::not_found("Dieses Konto gibt es nicht."))
}

impl Backend {
    pub async fn auth_accounts(&self) -> Value {
        accounts_json(&*self.accounts.lock().await)
    }

    pub async fn auth_set_active(&self, id: &str) -> ApiResult<Value> {
        let mut s = self.accounts.lock().await;
        s.set_active(parse_id(id)?)?;
        s.save()?;
        self.emit("accounts_changed", json!({}));
        Ok(accounts_json(&s))
    }

    pub async fn auth_remove(&self, id: &str) -> ApiResult<Value> {
        let mut s = self.accounts.lock().await;
        s.remove(parse_id(id)?)?;
        s.save()?;
        self.emit("accounts_changed", json!({}));
        Ok(accounts_json(&s))
    }

    /// Offline test account (dev only).
    pub async fn auth_add_offline(&self, name: &str) -> ApiResult<Value> {
        let acc = Account::offline(name.trim())
            .map_err(|_| ApiError::invalid("Name: 3–16 Zeichen, nur Buchstaben, Ziffern und _."))?;
        let mut s = self.accounts.lock().await;
        s.upsert(acc.clone());
        s.save()?;
        self.emit("accounts_changed", json!({}));
        Ok(account_json(&acc))
    }

    pub async fn auth_login_start(self: &Arc<Self>) -> ApiResult<Value> {
        let client_id = self.settings().client_id();
        let auth = Authenticator::new(client_id.as_deref())?;
        let code = auth.start_login().await?;
        let flow_id = util::random_id("flow");
        let cancel = CancelToken::new();
        self.flows.lock().unwrap().insert(flow_id.clone(), cancel.clone());
        let me = self.clone();
        let fid = flow_id.clone();
        let code2 = code.clone();
        tokio::spawn(async move {
            let status = |state: &str, extra: Value| {
                let mut v = json!({"flow_id": fid, "state": state});
                crate::util::merge(&mut v, &extra);
                me.emit("auth_status", v);
            };
            status("pending", json!({"step": "waiting"}));
            let res = async {
                let tokens = auth.poll_msa_token(&code2, &cancel).await?;
                status("pending", json!({"step": "xbox"}));
                auth.login_with_msa(tokens).await
            }
            .await;
            me.flows.lock().unwrap().remove(&fid);
            match res {
                Ok(acc) => {
                    let mut s = me.accounts.lock().await;
                    s.upsert(acc.clone());
                    let _ = s.set_active(acc.id);
                    if let Err(e) = s.save() {
                        tracing::warn!("cannot save accounts: {e}");
                    }
                    drop(s);
                    status("done", json!({"account": account_json(&acc)}));
                    me.emit("accounts_changed", json!({}));
                }
                Err(cb_auth::AuthError::Cancelled) => {}
                Err(e) => status("error", json!({"code": e.code(), "message": e.user_message()})),
            }
        });
        Ok(json!({
            "flow_id": flow_id,
            "user_code": code.user_code,
            "verification_uri": code.verification_uri,
            "expires_in": code.expires_in,
            "interval": code.interval,
        }))
    }

    pub fn auth_login_cancel(&self, flow_id: &str) {
        if let Some(c) = self.flows.lock().unwrap().remove(flow_id) {
            c.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::backend::testutil::backend;

    #[tokio::test]
    async fn offline_accounts() {
        let (_d, host, b) = backend();
        assert_eq!(b.auth_add_offline("x").await.unwrap_err().code, "invalid");
        let a = b.auth_add_offline("Dev").await.unwrap();
        assert_eq!(a["kind"], "offline");
        assert_eq!(a["state"], "ok");
        let accs = b.auth_accounts().await;
        assert_eq!(accs["active"], a["id"]);
        assert!(b.root().join("accounts.json").is_file());
        let auth = b.launch_auth(None).await.unwrap();
        assert_eq!(auth.name, "Dev");
        assert_eq!(auth.user_type, "legacy");
        let b2 = b.auth_add_offline("Zwei").await.unwrap();
        b.auth_set_active(b2["id"].as_str().unwrap()).await.unwrap();
        let accs = b.auth_remove(b2["id"].as_str().unwrap()).await.unwrap();
        assert_eq!(accs["accounts"].as_array().unwrap().len(), 1);
        assert_eq!(host.events_named("accounts_changed").len(), 4);
        // no client id → no_client_id
        assert_eq!(b.auth_login_start().await.unwrap_err().code, "no_client_id");
    }
}
