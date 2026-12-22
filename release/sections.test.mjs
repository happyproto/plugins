// `node --test release/`: every plugin's registry sections fit the limits
// the registry checks at publish (crates/hpy-plugin/src/artifact.rs in
// happyproto/cli): 2000 characters, counted as graphemes, and 20000 bytes.

import assert from 'node:assert/strict'
import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import test from 'node:test'

const MAX_GRAPHEMES = 2000
const MAX_BYTES = 20000
const SECTIONS = ['description', 'installation', 'security']

const root = join(import.meta.dirname, '..', 'plugins', 'happyview')

const files = readdirSync(root)
	.map((name) => join(root, name, 'hpy.toml'))
	.filter((path) => existsSync(path))

const segmenter = new Intl.Segmenter(undefined, { granularity: 'grapheme' })

const graphemes = (text) => [...segmenter.segment(text)].length

/** The `[release.sections]` entries that name a file, by section. */
function sectionPaths(toml) {
	const paths = {}
	let inSections = false
	for (const line of toml.split('\n')) {
		const table = line.match(/^\s*\[([^\]]+)\]/)
		if (table) {
			inSections = table[1].trim() === 'release.sections'
			continue
		}
		const entry = inSections && line.match(/^\s*([a-z]+)\s*=\s*"([^"]+)"/)
		if (entry && SECTIONS.includes(entry[1])) paths[entry[1]] = entry[2]
	}
	return paths
}

test('graphemes counts what a reader sees as one character', () => {
	assert.equal(graphemes('abc'), 3)
	assert.equal(graphemes('👩‍👩‍👧'), 1)
})

test('sectionPaths reads only [release.sections]', () => {
	const toml = `[project]\ndescription = "not this"\n\n[release.sections]\ndescription = "DESCRIPTION.md"\nsecurity = "SECURITY.md"\n\n[release]\nlicense = "MIT"\n`
	assert.deepEqual(sectionPaths(toml), {
		description: 'DESCRIPTION.md',
		security: 'SECURITY.md',
	})
})

for (const file of files) {
	const paths = sectionPaths(readFileSync(file, 'utf8'))

	test(`${file} names a description section`, () => {
		assert.ok(paths.description, 'no description in [release.sections]')
	})

	for (const [name, path] of Object.entries(paths)) {
		test(`${file} ${name} fits the registry's limits`, () => {
			const text = readFileSync(join(dirname(file), path), 'utf8')
			const count = graphemes(text)
			assert.ok(
				count <= MAX_GRAPHEMES,
				`${path} is ${count} characters; the registry takes at most ${MAX_GRAPHEMES}`,
			)
			const bytes = Buffer.byteLength(text)
			assert.ok(
				bytes <= MAX_BYTES,
				`${path} is ${bytes} bytes; the registry takes at most ${MAX_BYTES}`,
			)
		})
	}
}
