export interface Tile {
	c: number;
	s: number | null;
	value: number;
	children?: Tile[];
}
export interface Node {
	data: Tile;
	depth: number;
	height: number;
	value: number;
	parent: Node | null;
	children?: Node[];
	x0?: number;
	y0?: number;
	x1?: number;
	y1?: number;
	descendants(): Node[];
	eachBefore(fn: (n: Node) => void): Node;
	copy(): Node;
	links(): never[];
}

// shortcut: LayerChart's Treemap takes a d3-hierarchy node, and d3-hierarchy is not one of our
// dependencies; this gives d3's treemap layout the fields and methods it reads. Add d3-hierarchy
// and use its `hierarchy()` if another hierarchy layout is needed.
export function hierarchy(data: Tile, depth = 0, parent: Node | null = null): Node {
	const node = { data, depth, parent, value: data.value, height: 0 } as Node;
	if (data.children) {
		node.children = data.children
			.map((d) => hierarchy(d, depth + 1, node))
			.sort((a, b) => b.value - a.value);
		node.value = node.children.reduce((sum, n) => sum + n.value, 0);
		node.height = 1 + Math.max(0, ...node.children.map((n) => n.height));
	}
	node.descendants = () => [node, ...(node.children ?? []).flatMap((n) => n.descendants())];
	node.eachBefore = (fn) => (node.descendants().forEach(fn), node);
	node.copy = () => hierarchy(data);
	node.links = () => [];
	return node;
}
