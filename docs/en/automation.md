# Automation and data safety

## Check the plan

```sh
ympt seed check --filter actionable --json
ympt cache links --json
```

Read stdout as JSON and keep stderr separate. Inspect `summary.failed`, `items[].status` and, after execution, `items[].result`. The daemon emits one report per run. Exit 0 includes empty results, 1 means a runtime failure, 2 indicates invalid input or configuration, and 3 signals partial failure. Recheck client state before retrying. Never pass `-y` without permission to write.

## Protect the source

Takeover is only for tasks you are authorized to manage. Verify `expected_user_id` and allow only known source accounts. The default tracker update acts on matching info hashes. Explicit replace mode can remove an old task after confirming the new one. It keeps the files. If verification times out, both tasks may remain.

Hard links require matching file order and lengths, accessible source data and a single filesystem mount. The CLI verifies the content before linking and requests a client recheck. Linked tasks stay paused. Do not repair or overwrite linked content since it shares the source bytes.

## Schedule runs

`ympt daemon` runs in the foreground without asking for confirmation. Review startup behavior and interval first. Check health using `ympt daemon --health` with the same home directory. Set an independent token for the inbound webhook, keep the listener private and use TLS across hosts. HTTP 202 means queued, not completed. Keep periodic scans as a fallback. See [payloads and notification formats](../advanced.md).
