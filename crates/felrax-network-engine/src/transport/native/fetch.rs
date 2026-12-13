use super::{
    FETCH_MAX_BYTES, FETCH_PAGE_SIZE, HistoryFilter, TransportConfig, configured_endpoint,
    group_filtered_request,
};
use crate::proto::message::{FetchPage, FetchRequest, felrax_bus_client::FelraxBusClient};
use anyhow::{Context, Result};
use std::time::{Duration, Instant};
use tonic::transport::Channel;
pub(super) async fn fetch_page(
    client: &mut FelraxBusClient<Channel>,
    config: &TransportConfig,
    after_cursor: u64,
    before_cursor: u64,
    newest_first: bool,
    skip_message_count: bool,
) -> Result<FetchPage> {
    fetch_page_with_filter(
        client,
        config,
        after_cursor,
        before_cursor,
        newest_first,
        HistoryFilter::ExcludeRetainedState,
        skip_message_count,
    )
    .await
}

pub(super) async fn fetch_page_with_filter(
    client: &mut FelraxBusClient<Channel>,
    config: &TransportConfig,
    after_cursor: u64,
    before_cursor: u64,
    newest_first: bool,
    filter: HistoryFilter,
    skip_message_count: bool,
) -> Result<FetchPage> {
    send_fetch(
        client,
        config,
        FetchRequest {
            after_cursor,
            before_cursor,
            limit: FETCH_PAGE_SIZE,
            newest_first,
            max_bytes: FETCH_MAX_BYTES,
            exclude_retained_state_history: matches!(
                filter,
                HistoryFilter::ExcludeRetainedState | HistoryFilter::ExcludeState
            ),
            retained_state_only: matches!(filter, HistoryFilter::RetainedStateOnly),
            exclude_state: matches!(filter, HistoryFilter::ExcludeState),
            skip_message_count,
            ..FetchRequest::default()
        },
    )
    .await
}

pub(super) async fn fetch_snapshot_page(
    client: &mut FelraxBusClient<Channel>,
    config: &TransportConfig,
    before_cursor: u64,
    skip_message_count: bool,
) -> Result<FetchPage> {
    send_fetch(
        client,
        config,
        FetchRequest {
            before_cursor,
            limit: FETCH_PAGE_SIZE,
            newest_first: true,
            max_bytes: FETCH_MAX_BYTES,
            current_state_only: true,
            sender_scoped_state: true,
            skip_message_count,
            ..FetchRequest::default()
        },
    )
    .await
}

async fn send_fetch(
    client: &mut FelraxBusClient<Channel>,
    config: &TransportConfig,
    request: FetchRequest,
) -> Result<FetchPage> {
    let started = Instant::now();
    let after_cursor = request.after_cursor;
    let mut request = group_filtered_request(request, config)?;
    request.set_timeout(Duration::from_secs(30));
    let page = tokio::time::timeout(Duration::from_secs(30), client.fetch(request))
        .await
        .context("history page fetch timed out")??
        .into_inner();
    log::debug!(
        "History page fetched after={} items={} has_more={} fetch_ms={}",
        after_cursor,
        page.items.len(),
        page.has_more,
        started.elapsed().as_millis(),
    );
    Ok(page)
}

pub async fn fetch_history_page(addr: &str, request: FetchRequest) -> Result<FetchPage> {
    let config = TransportConfig::new(addr);
    let channel = configured_endpoint(config.endpoint.clone())?
        .connect()
        .await
        .context("failed to connect for fetch")?;
    let mut client = FelraxBusClient::new(channel);
    Ok(client
        .fetch(group_filtered_request(request, &config)?)
        .await?
        .into_inner())
}
