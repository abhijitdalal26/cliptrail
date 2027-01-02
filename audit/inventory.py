"""Source line ranges are inclusive. Expand a range with git show BASE:path."""
import csv
import json
import re
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
BASE = json.loads((HERE/'protocol.json').read_text())['baseline']
# Each boundary starts a new run of source claims. R = implementation description,
# E = enforceable constraint, J = product judgment or external evidence.
BOUNDARIES = {
    '.devin/blueprint.yaml':'1E 11R 27E',
    'AGENTS.md':'1R 7J 16E 21J 23R',
    'CLAUDE.md':'1R 7J 8E 9R 11E 12R 13E 14J 15R 17E 18J 19R 21J 25E 28R 29J',
    'CODE_OF_CONDUCT.md':'1J',
    'CONTRIBUTING.md':'1J 11E 15R 19J 22E 23R',
    'README.md':'1J 16E 18R 43J 51R 93J 108R 125J',
    'ROADMAP.md':'1J 3R 22J',
    'SECURITY.md':'1J 5R 9E 17J',
    'apps/android-spike/README.md':'1J 8E 12R 38E 50J',
    'apps/desktop/ANDROID.md':'1J 10R 40E 65J 94R 111J',
    'branding/README.md':'1J 7R 46E',
    'crates/clipd-mcp/README.md':'1R 9E 17R 42J 50E',
    'docker/README.md':'1R 15J 54E 64R',
    'docs/adr/0001-off-lan-sync.md':'1J 26R 58J',
    'docs/adr/0002-local-db-encryption.md':'1J 31E 48R 65J',
    'docs/android-plan.md':'1J 52R 114E 121R 174R 214J',
    'docs/build-plan.md':'1J 23R 58J',
    'docs/code-signing.md':'1J 25E 75J',
    'docs/dependency-review.md':'1J 19E 34J 62E',
    'docs/feature-candidates.md':'1J',
    'docs/implementation-status.md':'1R 63E 81J 106R 134J',
    'docs/linux.md':'1J 7R 40E',
    'docs/market-research.md':'1J',
    'docs/product-spec.md':'1J 27R 45R 73E 99R 119J',
    'docs/reference-codebases.md':'1J',
    'docs/release.md':'1E 18J 36E 43R 59J',
    'docs/scorecard.md':'1J 9E',
    'docs/system-design.md':'1R 73E 102R 131E 174R 194E 213J',
    'docs/technical-blueprint.md':'1J 30R 49J 93E 120R 130J',
    'third_party/README.md':'1R 9J 16R 31E',
    'third_party/libsqlite3-sys/README.md':'1J 15R 151E 217J',
}
RETIRED = {'CLAUDE.md','docs/android-plan.md','docs/build-plan.md',
           'docs/technical-blueprint.md','docs/system-design.md','docs/product-spec.md'}
PATTERN = re.compile(r'(?i)(\.(?:md|mdx|mdc|adoc|rst|html|txt)$|(^|/)(?:\.cursorrules|license|notice|copying)$|(^|/)\.(?:agents|cursor|claude|codex|devin)/)')
def inventory():
    paths = subprocess.check_output(['git','ls-tree','--full-tree','-rl',BASE],cwd=HERE).decode().splitlines()
    for line in paths:
        meta,p = line.split('\t',1)
        if not PATTERN.search(p):
            continue
        size = int(meta.split()[-1])
        if p not in BOUNDARIES:
            assert p.endswith(('.html','.txt')) or '/LICENSE' in p or p=='LICENSE',p
            yield p,size,'public or legal','retain','1-end:J'
            continue
        text = subprocess.check_output(['git','show',BASE+':'+p],cwd=HERE).decode('utf8').splitlines()
        starts = [(int(x[:-1]),x[-1]) for x in BOUNDARIES[p].split()]
        assert starts[0][0]==1
        spans = []
        for (start,kind),(end,_) in zip(starts,starts[1:]+[(len(text)+1,'')]):
            assert start < end and kind in 'REJ'
            spans.append(f'{start}-{end-1}:{kind}')
        role = 'automatic' if p in ('AGENTS.md','CLAUDE.md') else 'required read' if p in (
            'docs/build-plan.md','docs/system-design.md','docs/technical-blueprint.md',
            'docs/product-spec.md','docs/market-research.md','docs/reference-codebases.md') else 'agent setup' if p=='.devin/blueprint.yaml' else 'reference'
        action = 'retire' if p in RETIRED else 'prune' if p in ('.devin/blueprint.yaml','AGENTS.md','CONTRIBUTING.md','README.md','docs/reference-codebases.md') else 'retain'
        yield p,size,role,action,' '.join(spans)

if __name__=='__main__':
    with (HERE/'inventory.csv').open('w',encoding='utf8',newline='') as out:
        writer=csv.writer(out,lineterminator='\n')
        writer.writerow(['baseline_path','bytes','role','action','claim_ranges'])
        writer.writerows(inventory())
