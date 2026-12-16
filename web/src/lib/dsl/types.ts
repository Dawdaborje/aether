/** Field widget types used by `<field fieldType="…">` / JSON `fieldType`. */
export type FieldType =
	| 'char'
	| 'text'
	| 'integer'
	| 'float'
	| 'decimal'
	| 'boolean'
	| 'date'
	| 'datetime'
	| 'selection'
	| 'many2one'
	| 'link'
	| 'many2many'
	| 'badge'
	| 'avatar'
	| 'currency'
	| 'binary'
	| 'image'
	| 'file'
	| 'json'
	| 'progress'
	| 'phone'
	| 'markdown';

export type ViewType =
	| 'list'
	| 'form'
	| 'kanban'
	| 'dashboard'
	| 'board'
	| 'chart_builder'
	| 'calendar'
	| 'tree'
	| 'pivot'
	| 'graph'
	| 'gantt'
	| 'report_builder'
	| 'map';

export type ButtonVariant = 'default' | 'outline' | 'secondary' | 'destructive' | 'ghost' | 'link';

export interface PageNodeBase {
	type: string;
	name?: string;
	title?: string;
	label?: string;
	children?: PageNode[];
	[key: string]: unknown;
}

export interface PageNode extends PageNodeBase {
	type: string;
}

export interface PageDef extends PageNode {
	type: 'page';
	route?: string;
	title: string;
}

export interface BuildPageResult {
	page: PageDef;
	warnings: string[];
}
