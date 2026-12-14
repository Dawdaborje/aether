import { describe, expect, it } from 'vite-plus/test';
import { layout, move, remove, setValue, toChain, type FlowNode } from './chain';

const node = (id: string, kind: string, rank: number, fixed = false): FlowNode => ({
	id,
	kind,
	rank,
	fixed,
	label: kind,
	summary: '',
	fields: [{ name: 'a', label: 'A', type: 'text', value: `of ${id}` }]
});

const nodes = () => [
	node('t', 'trigger', 0, true),
	node('c', 'condition', 1),
	node('s1', 'set', 2),
	node('s2', 'notify', 2)
];
const ids = (list: FlowNode[]) => list.map((n) => n.id);

describe('chain', () => {
	it('keeps a fixed node when asked to remove it', () => {
		expect(ids(remove(nodes(), 't'))).toEqual(['t', 'c', 's1', 's2']);
		expect(ids(remove(nodes(), 's1'))).toEqual(['t', 'c', 's2']);
	});

	it('moves a node only within its rank', () => {
		expect(ids(move(nodes(), 's2', -1))).toEqual(['t', 'c', 's2', 's1']);
		expect(ids(move(nodes(), 's1', -1))).toEqual(['t', 'c', 's1', 's2']);
		expect(ids(move(nodes(), 's2', 1))).toEqual(['t', 'c', 's1', 's2']);
	});

	it('carries ids, kinds and values in order', () => {
		const changed = setValue(nodes(), 's1', 'a', 'typed');
		expect(toChain(changed).nodes.slice(2)).toEqual([
			{ id: 's1', kind: 'set', values: { a: 'typed' } },
			{ id: 's2', kind: 'notify', values: { a: 'of s2' } }
		]);
	});

	it('lays nodes out in one column in rank order with an edge between neighbours', () => {
		const [t, c, s1, s2] = nodes();
		const drawn = layout([s1, t, s2, c]);
		expect(drawn.nodes.map((n) => n.id)).toEqual(['t', 'c', 's1', 's2']);
		expect(drawn.nodes.map((n) => n.position.x)).toEqual([0, 0, 0, 0]);
		expect(drawn.nodes[1].position.y).toBeGreaterThan(drawn.nodes[0].position.y);
		expect(drawn.edges.map((e) => [e.source, e.target])).toEqual([
			['t', 'c'],
			['c', 's1'],
			['s1', 's2']
		]);
	});
});
