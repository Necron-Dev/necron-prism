use std::collections::BTreeMap;
use std::time::Duration;

use anyhow::{Context, Result};
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};
use reqwest::{Client, StatusCode, Url};
use serde::Deserialize;

use super::{JoinDecision, JoinRequest, TrafficBody};
use crate::config::ApiConfig;

pub(in crate::proxy) struct HttpApi {
    client: Client,
    join_url: Url,
    traffic_url: Url,
    closed_url: Url,
}

#[derive(Deserialize)]
struct Response<T> {
    data: T,
}

#[derive(Deserialize)]
struct JoinAllowed {
    host_addr: String,
    rewrite_host_addr: Option<String>,
    connect_id: Option<String>,
}

#[derive(Deserialize)]
struct JoinDenied {
    kick_reason: String,
}

#[derive(Deserialize)]
struct TrafficResult {
    connections_to_end: Vec<String>,
}

impl HttpApi {
    pub(super) fn new(config: &ApiConfig) -> Result<Self> {
        let mut headers = HeaderMap::new();
        if let Some(token) = &config.bearer_token {
            let mut value = HeaderValue::try_from(format!("Bearer {token}"))
                .context("invalid api.bearer_token header")?;
            value.set_sensitive(true);
            headers.insert(AUTHORIZATION, value);
        }
        let base_url = Url::parse(
            config
                .base_url
                .as_deref()
                .context("http api requires api.base_url")?,
        )
        .context("invalid api.base_url")?;

        Ok(Self {
            client: Client::builder()
                .default_headers(headers)
                .timeout(Duration::from_millis(config.timeout_ms))
                .build()
                .context("build http client")?,
            join_url: base_url.join("v2/open").context("invalid join url")?,
            traffic_url: base_url.join("v2/traffic").context("invalid traffic url")?,
            closed_url: base_url.join("v2/closed").context("invalid closed url")?,
        })
    }

    pub(super) async fn join(&self, request: &JoinRequest<'_>) -> Result<JoinDecision> {
        async {
            let response = self
                .client
                .get(self.join_url.clone())
                .query(request)
                .send()
                .await?;
            Ok::<_, reqwest::Error>(match response.status() {
                StatusCode::OK => {
                    let allowed = response.json::<Response<JoinAllowed>>().await?.data;
                    JoinDecision::Allow {
                        target_addr: allowed.host_addr,
                        rewrite_addr: allowed.rewrite_host_addr,
                        connection_id: allowed.connect_id,
                    }
                }
                StatusCode::UNAUTHORIZED
                | StatusCode::FORBIDDEN
                | StatusCode::SERVICE_UNAVAILABLE => JoinDecision::Deny {
                    kick_reason: response
                        .json::<Response<JoinDenied>>()
                        .await?
                        .data
                        .kick_reason,
                },
                status => JoinDecision::Deny {
                    kick_reason: format!("join API returned {status}"),
                },
            })
        }
        .await
        .map_err(reqwest::Error::without_url)
        .context("join api request failed")
    }

    pub(super) async fn traffic(
        &self,
        entries: &BTreeMap<String, TrafficBody>,
    ) -> Result<Vec<String>> {
        let result = self
            .client
            .post(self.traffic_url.clone())
            .json(entries)
            .send()
            .await
            .and_then(|response| response.error_for_status())
            .context("traffic api request failed")?
            .json::<Response<TrafficResult>>()
            .await?;
        Ok(result.data.connections_to_end)
    }

    pub(super) async fn closed(&self, cid: &str, send: u64, recv: u64) -> Result<()> {
        self.client
            .get(self.closed_url.clone())
            .query(&[("cid", cid)])
            .query(&[("send", send), ("recv", recv)])
            .send()
            .await
            .and_then(|response| response.error_for_status())
            .context("closed api request failed")?;
        Ok(())
    }
}
