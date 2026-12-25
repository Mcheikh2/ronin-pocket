#!/bin/sh
# Records a deploy event with pocket-agent, so Ronin Pocket shows it in DEPLOYS.
# Call it from a deploy script or a CI job that runs on the server (as the agent's user):
#
#   ./deploy-hook.sh shop-api 1.4.3 started  "Release 1.4.3"
#   ./deploy-hook.sh shop-api 1.4.3 succeeded
#   ./deploy-hook.sh shop-api 1.4.3 failed   "Health check failed"
#
# Status is one of: started, succeeded, failed, rolled_back.
# Optional environment: DEPLOY_ENV (default production), POCKET_AGENT_CONFIG (config path),
# DEPLOY_COMMIT (default: `git rev-parse HEAD` in the current folder, when it is a git checkout).
# If the agent is not running, the event is queued and recorded when it starts.
set -eu

if [ "$#" -lt 3 ]; then
  echo "usage: $0 PROJECT VERSION STATUS [MESSAGE]" >&2
  exit 2
fi

project=$1
version=$2
status=$3
message=${4:-}
commit=${DEPLOY_COMMIT:-$(git rev-parse --short=12 HEAD 2>/dev/null || true)}
actor=${USER:-${USERNAME:-deploy}}

set -- notify deploy --project "$project" --version "$version" --status "$status" \
  --environment "${DEPLOY_ENV:-production}" --actor "$actor"
if [ -n "$commit" ]; then set -- "$@" --commit "$commit"; fi
if [ -n "$message" ]; then set -- "$@" --message "$message"; fi
if [ -n "${POCKET_AGENT_CONFIG:-}" ]; then set -- "$@" --config "$POCKET_AGENT_CONFIG"; fi

exec pocket-agent "$@"
