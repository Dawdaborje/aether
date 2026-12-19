/**
 * The `<flow>` widget's data: a single column of steps, each with a small form. It knows nothing about what the
 * steps mean; the page's functions do.
 */
import type { Edge, Node } from '@xyflow/svelte';

export type FlowField = {
	name: string;
	label: string;
	type: 'text' | 'longtext' | 'number' | 'choice' | 'choices' | 'boolean';
	value: unknown;
	options?: { value: string; label: string }[];
	/** A `choice` with a search box, for long lists. */
	search?: boolean;
	/** Ask the source again when this changes: other fields depend on it. */
	reload?: boolean;
	help?: string;
};
export type FlowNode = {
	id: string;
	kind: string;
	label: string;
	summary: string;
	/** Nodes are drawn by rank, and moved only among their own. */
	rank: number;
	/** Cannot be removed. */
	fixed: boolean;
	fields: FlowField[];
};
export type FlowData = {
	title: string;
	read_only: boolean;
	notice?: string;
	nodes: FlowNode[];
	palette: { kind: string; label: string }[];
};
export type Chain = { nodes: { id: string; kind: string; values: Record<string, unknown> }[] };
export type FlowResult = {
	message?: string;
	redirect?: string;
	report?: string[];
	errors?: { node: string | null; message: string }[];
};

const ordered = (nodes: FlowNode[]) => [...nodes].sort((a, b) => a.rank - b.rank);

export function toChain(nodes: FlowNode[]): Chain {
	return {
		nodes: ordered(nodes).map((node) => ({
			id: node.id,
			kind: node.kind,
			values: Object.fromEntries(node.fields.map((field) => [field.name, field.value]))
		}))
	};
}

export function setValue(nodes: FlowNode[], id: string, name: string, value: unknown): FlowNode[] {
	return nodes.map((node) =>
		node.id !== id
			? node
			: {
					...node,
					fields: node.fields.map((field) => (field.name === name ? { ...field, value } : field))
				}
	);
}

export function remove(nodes: FlowNode[], id: string): FlowNode[] {
	return nodes.filter((node) => node.fixed || node.id !== id);
}

export function move(nodes: FlowNode[], id: string, by: -1 | 1): FlowNode[] {
	const list = ordered(nodes);
	const from = list.findIndex((node) => node.id === id);
	const to = from + by;
	if (from < 0 || list[to]?.rank !== list[from].rank) return list;
	[list[from], list[to]] = [list[to], list[from]];
	return list;
}

const GAP = 110;

export function layout(nodes: FlowNode[]): { nodes: Node[]; edges: Edge[] } {
	const list = ordered(nodes);
	return {
		nodes: list.map((node, at) => ({
			id: node.id,
			position: { x: 0, y: at * GAP },
			type: 'step',
			data: { label: node.label, summary: node.summary }
		})),
		edges: list.slice(1).map((node, at) => ({
			id: `${list[at].id}-${node.id}`,
			source: list[at].id,
			target: node.id
		}))
	};
}
