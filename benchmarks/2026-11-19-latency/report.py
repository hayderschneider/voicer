#!/usr/bin/env python3
"""Validate run coverage and summarize accuracy/latency without pooling clip lengths."""
import argparse
import json
from pathlib import Path
import statistics as stats


def read(path):
    return [json.loads(line) for line in path.read_text().splitlines()]


def main():
    p = argparse.ArgumentParser()
    p.add_argument('results', type=Path)
    p.add_argument('--repeats', type=int, default=4)
    a = p.parse_args()
    rows = read(a.results / 'offline.jsonl')
    names = list(dict.fromkeys(r['engine'] for r in rows))
    clips = list(dict.fromkeys(r['clip'] for r in rows))
    expected = {(n, c, r) for n in names for c in clips for r in range(a.repeats)}
    actual = [(r['engine'], r['clip'], r['repeat']) for r in rows]
    if set(actual) != expected or len(actual) != len(expected):
        raise RuntimeError('Incomplete or duplicate benchmark results')
    table = ['| Engine | Mean recognition ms | Corpus WER | Clean WER | Noisy WER |',
             '|---|---:|---:|---:|---:|']
    summaries = {}
    for name in names:
        group = [r for r in rows if r['engine'] == name]
        summary = {}
        for category, subset in [('all', group), ('clean', [r for r in group if 'noisy' not in r['clip']]),
                                  ('noisy', [r for r in group if 'noisy' in r['clip']]),
                                  ('en', [r for r in group if r['clip'].startswith('en-')]),
                                  ('de', [r for r in group if r['clip'].startswith('de-')])]:
            if not subset:
                continue
            summary[category] = dict(runs=len(subset), mean_ms=stats.mean(r['wall_ms'] for r in subset),
                                     wer=sum(r['word_errors'] for r in subset) / sum(r['reference_words'] for r in subset),
                                     deletions=sum(r['deletions'] for r in subset),
                                     insertions=sum(r['insertions'] for r in subset),
                                     substitutions=sum(r['substitutions'] for r in subset))
        summaries[name] = summary
        table.append(f"| {name} | {summary['all']['mean_ms']:.1f} | " +
                     ' | '.join(f"{100 * summary[c]['wer']:.1f}%" if c in summary else '—' for c in ['all', 'clean', 'noisy']) + ' |')
    table += ['', '| Clip | ' + ' | '.join(names) + ' |', '|---|' + '---:|' * len(names)]
    transcripts = []
    for clip in clips:
        table.append('| ' + clip + ' | ' + ' | '.join(
            f"{stats.median(r['wall_ms'] for r in rows if r['engine'] == n and r['clip'] == clip):.1f}" for n in names) + ' |')
        transcripts += [f'## {clip}', '']
        for name in names:
            subset = [r for r in rows if r['engine'] == name and r['clip'] == clip]
            versions = sorted(set(r['text'].strip() for r in subset))
            transcripts += [f'### {name}', '', *[f'> {text}' for text in versions], '']
    (a.results / 'accuracy-summary.json').write_text(json.dumps(summaries, indent=2) + '\n')
    (a.results / 'tables.md').write_text('\n'.join(table) + '\n')
    (a.results / 'transcripts.md').write_text('\n'.join(transcripts) + '\n')
    print('\n'.join(table))


if __name__ == '__main__':
    main()
