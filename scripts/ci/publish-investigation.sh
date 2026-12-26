#!/usr/bin/env bash
# Turns the result of the investigate-failure workflow into a pull request or an issue.
# Runs on a fresh checkout of main, with a token that can write. The result comes from Claude: treat it as data.
#   publish-investigation.sh <folder with result.json and fix.patch>
# Needs: RUN_ID, RUN_URL (without the id), LABEL, GH_TOKEN, GH_REPO, GITHUB_RUN_ID
set -euo pipefail
dir=$1
patch=$dir/fix.patch
body=$(mktemp)

# A field of the result. No "@name" in it may notify someone.
field() { jq -er --arg k "$1" --argjson n "$2" '.[$k] | strings | .[0:$n]' "$dir/result.json" 2>/dev/null | sed 's/@/@\xe2\x80\x8b/g'; }
result=$(field result 20 || true)
title=$(field title 120 | tr -d '\r' | head -n 1 || true)
note=

if [ -z "$title" ] || [ -z "$result" ]; then
  result=issue
  title='bot-tests が失敗しています（自動調査は完了しませんでした）'
  note='自動調査が結果を出さずに終わりました。利用枠の上限、時間切れ、認証の期限切れなどが考えられます。調査の記録を確認してください。'
fi

if [ "$result" = fix ]; then
  if [ ! -s "$patch" ]; then
    result=issue; note='「修正した」という報告でしたが、変更がありませんでした。'
  elif ! git apply --index --binary "$patch"; then
    git reset -q --hard
    result=issue; note='修正案を今の main に適用できませんでした。修正案は調査の記録の artifact「result」にあります。'
  elif git -c core.quotepath=off diff --cached --name-only --no-renames | grep -iE '(^|/)"?(\.(github|claude|git[a-z]*)(/|$)|(CLAUDE|AGENTS)(\.local)?\.md$|\.mcp\.json$)' > /dev/null; then
    git reset -q --hard
    result=issue; note='修正案が、自動では変更しない設定のファイル（.github など）を含んでいたため、PR にしませんでした。修正案は調査の記録の artifact「result」にあります。'
  elif git diff --cached --numstat | grep -P '^-\t-\t' > /dev/null; then
    git reset -q --hard
    result=issue; note='修正案がバイナリのファイルを含んでいたため、PR にしませんでした。修正案は調査の記録の artifact「result」にあります。'
  fi
fi

{
  [ -z "$note" ] || printf '> [!WARNING]\n> %s\n\n' "$note"
  if [ "$result" = fix ]; then
    # shim/src also holds the unit tests of the shim; build files run on the maintainer's machine
    changed=$(git -c core.quotepath=off diff --cached --name-only --no-renames | grep -E '^"?(tests|scripts|tools|shim/src)/|/src/test/|(^|/)"?(build\.(sh|rs)|Cargo\.(toml|lock))"?$' || true)
    [ -z "$changed" ] || printf '> [!IMPORTANT]\n> 試験やビルドに関わるファイルが変更されています。試験を緩めていないか、不審な処理や依存が増えていないか確認してください。\n>\n%s\n\n' "$(sed 's/.*/> - `&`/' <<< "$changed")"
  fi
  field report 30000 || true
  printf '\n\n---\nClaude による自動調査です。内容を確認してから取り込んでください。\n'
  printf -- '- 失敗した実行: %s/%s\n- 調査の記録: %s/%s\n' "$RUN_URL" "$RUN_ID" "$RUN_URL" "$GITHUB_RUN_ID"
  [ "$result" = fix ] || printf '\nこの Issue が開いている間は、次の自動調査は動きません。\n'
} > "$body"

gh label create "$LABEL" --color d73a4a --description '定期実行の失敗（自動調査）' --force

if [ "$result" = fix ]; then
  branch=claude/ci-fix-$GITHUB_RUN_ID-${GITHUB_RUN_ATTEMPT:-1}
  git switch -q -c "$branch"
  git -c user.name='github-actions[bot]' -c user.email='41898282+github-actions[bot]@users.noreply.github.com' commit -q -m "$title" -m "Found and written by Claude after a failed run: $RUN_URL/$RUN_ID"
  git push origin "HEAD:refs/heads/$branch"
  if ! gh pr create --base main --head "$branch" --title "$title" --body-file "$body" --label "$LABEL"; then
    # Leave something open, or the same investigation would run again tomorrow
    printf '\nPR を作成できませんでした。修正案はブランチ `%s` にあります。\n' "$branch" >> "$body"
    gh issue create --title "$title" --body-file "$body" --label "$LABEL"
    exit
  fi
  # A pull request opened with the workflow token does not start the tests by itself.
  gh workflow run bot-tests.yml --ref "$branch" || echo "::warning::Could not start bot-tests on $branch. Start it by hand."
else
  gh issue create --title "$title" --body-file "$body" --label "$LABEL"
fi
