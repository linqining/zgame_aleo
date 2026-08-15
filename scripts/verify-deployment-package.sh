#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
leo_bin="${1:-leo}"
bundle_parent="$(mktemp -d "${TMPDIR:-/tmp}/zgame-aleo-leo-validation.XXXXXX")"
bundle_dir="$bundle_parent/bundle"

cleanup() {
  rm -rf "$bundle_parent"
}
trap cleanup EXIT

command -v "$leo_bin" >/dev/null

cargo run -q --manifest-path "$repo_root/Cargo.toml" \
  -p aleo-deployment --bin deployment_programs -- "$bundle_dir"
"$leo_bin" build --path "$bundle_dir" \
  --network testnet --disable-update-check -q

test -f "$bundle_dir/build/zgame_poker_state_v1/zgame_poker_state_v1.aleo"
test -f "$bundle_dir/build/zgame_poker_betting_core_v1/zgame_poker_betting_core_v1.aleo"
test -f "$bundle_dir/build/zgame_poker_betting_raise_v1/zgame_poker_betting_raise_v1.aleo"
test -f "$bundle_dir/build/zgame_poker_betting_bet_v1/zgame_poker_betting_bet_v1.aleo"
test -f "$bundle_dir/build/zgame_poker_betting_reveal_v1/zgame_poker_betting_reveal_v1.aleo"
test -f "$bundle_dir/build/zgame_poker_round_check_v1/zgame_poker_round_check_v1.aleo"
test -f "$bundle_dir/build/zgame_poker_round_call_v1/zgame_poker_round_call_v1.aleo"
test -f "$bundle_dir/build/zgame_poker_round_fold_v1/zgame_poker_round_fold_v1.aleo"
test -f "$bundle_dir/build/zgame_stl_toc_v1/zgame_stl_toc_v1.aleo"
test -f "$bundle_dir/build/zgame_stl_tot_v1/zgame_stl_tot_v1.aleo"
test -f "$bundle_dir/build/zgame_stl_nex_v1/zgame_stl_nex_v1.aleo"
test -f "$bundle_dir/build/zgame_stl_srd_v1/zgame_stl_srd_v1.aleo"
test -f "$bundle_dir/build/zgame_stl_srr_v1/zgame_stl_srr_v1.aleo"
test -f "$bundle_dir/build/zgame_stl_std_v1/zgame_stl_std_v1.aleo"
test -f "$bundle_dir/build/zgame_stl_str_v1/zgame_stl_str_v1.aleo"
test -f "$bundle_dir/build/zgame_deploy_helper_v1/zgame_deploy_helper_v1.aleo"

echo "Leo deployment package validation passed"
