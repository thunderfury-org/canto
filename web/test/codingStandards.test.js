import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const testRoot = dirname(fileURLToPath(import.meta.url));
const srcRoot = join(testRoot, '../src');

function walkFiles(dir, pattern) {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return walkFiles(path, pattern);
    return pattern.test(name) ? [path] : [];
  });
}

test('web/src never calls browser native window.confirm', () => {
  const hits = walkFiles(srcRoot, /\.(svelte|js)$/).flatMap((path) => {
    const lines = readFileSync(path, 'utf8').split('\n');
    return lines.flatMap((line, index) =>
      /\bwindow\.confirm\s*\(|\bglobalThis\.confirm\s*\(|(?<!\.)\bconfirm\s*\((?![^)]*\)\s*\{)/.test(
        line,
      )
        ? [`${relative(srcRoot, path)}:${index + 1}: ${line.trim()}`]
        : [],
    );
  });

  assert.deepEqual(hits, []);
});

test('web/src uses canonical template inheritance terminology from CONTEXT.md', () => {
  const contextAvoidTerms = [
    '父配置',
    '子配置',
    '母模板',
    '补丁模板',
    '覆写模板',
    '补丁',
    '配置档案',
    '节点池',
    '公共片段',
  ];
  const extraLegacyBannedTerms = ['变体模板'];
  const contextDoc = readFileSync(join(srcRoot, '../../CONTEXT.md'), 'utf8');
  for (const term of contextAvoidTerms) {
    assert.ok(contextDoc.includes(term), `expected CONTEXT.md to list avoided term: ${term}`);
  }
  const pattern = new RegExp([...contextAvoidTerms, ...extraLegacyBannedTerms].join('|'));

  const hits = walkFiles(srcRoot, /\.(svelte|js)$/).flatMap((path) => {
    const lines = readFileSync(path, 'utf8').split('\n');
    return lines.flatMap((line, index) =>
      pattern.test(line) ? [`${relative(srcRoot, path)}:${index + 1}: ${line.trim()}`] : [],
    );
  });

  assert.deepEqual(hits, []);
});

test('web/src uses canonical gateway terminology from CONTEXT.md', () => {
  const gatewayAvoidTerms = [
    'IPv6 模式',
    '代理模式',
    '双栈模式',
    '大陆 IP 源地址',
    '网关面板',
    '节点面板',
    '代理内核',
    '内核升级',
    '热更新',
    '管理口令',
  ];
  const contextDoc = readFileSync(join(srcRoot, '../../CONTEXT.md'), 'utf8');
  for (const term of gatewayAvoidTerms) {
    assert.ok(contextDoc.includes(term), `expected CONTEXT.md to list avoided term: ${term}`);
  }
  const pattern = new RegExp(gatewayAvoidTerms.join('|'));

  const hits = walkFiles(srcRoot, /\.(svelte|js)$/).flatMap((path) => {
    const lines = readFileSync(path, 'utf8').split('\n');
    return lines.flatMap((line, index) =>
      pattern.test(line) ? [`${relative(srcRoot, path)}:${index + 1}: ${line.trim()}`] : [],
    );
  });

  assert.deepEqual(hits, []);
});

test('Svelte components delegate /api calls to store.svelte.js (except rulesets)', () => {
  const hits = walkFiles(srcRoot, /\.svelte$/).flatMap((path) => {
    const rel = relative(srcRoot, path);
    if (rel === 'views/RuleSetsEditor.svelte') return [];
    const lines = readFileSync(path, 'utf8').split('\n');
    return lines.flatMap((line, index) =>
      /\bfetch\s*\(/.test(line) ? [`${rel}:${index + 1}: ${line.trim()}`] : [],
    );
  });

  assert.deepEqual(hits, []);
});

test('svelte components import WHOLE_OVERRIDE_MODULES from templateOverlay.js instead of duplicating lists', () => {
  const hits = walkFiles(srcRoot, /\.svelte$/).flatMap((path) => {
    const content = readFileSync(path, 'utf8');
    if (
      /['"]ntp['"][\s\S]{0,80}['"]certificate['"][\s\S]{0,80}['"]services['"]/.test(content) ||
      /['"]node_groups['"]\s*,\s*['"]policy_groups['"]\s*,\s*['"]rule_sets['"]/.test(content)
    ) {
      return [relative(srcRoot, path)];
    }
    return [];
  });

  assert.deepEqual(hits, []);
});

test('svelte components rely on templateOverlay.js seam helpers instead of raw canonical or base rule primitives', () => {
  const forbidden =
    /\b(?:canonicalJsonKey|canonicalizeJson|canonicalJsonEqual|getBaseRulesForScope|isBaseRuleSuppressed)\b/;
  const hits = walkFiles(srcRoot, /\.svelte$/).flatMap((path) => {
    const lines = readFileSync(path, 'utf8').split('\n');
    return lines.flatMap((line, index) =>
      forbidden.test(line) ? [`${relative(srcRoot, path)}:${index + 1}: ${line.trim()}`] : [],
    );
  });

  assert.deepEqual(hits, []);
});

test('every web/src/data/*.js module has a matching web/test/<module>.test.js unit test', () => {
  const dataDir = join(srcRoot, 'data');
  const legacyTestNames = {
    'confirm.js': 'confirmModal.test.js',
  };
  const missing = readdirSync(dataDir)
    .filter((name) => name.endsWith('.js') && !name.endsWith('.svelte.js'))
    .flatMap((name) => {
      const expected = legacyTestNames[name] ?? `${name.slice(0, -3)}.test.js`;
      return existsSync(join(testRoot, expected)) ? [] : [`data/${name} -> test/${expected}`];
    });

  assert.deepEqual(missing, []);
});
