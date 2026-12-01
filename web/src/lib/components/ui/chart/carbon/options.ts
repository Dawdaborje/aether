/**
 * A board card as Carbon Charts data and options. Pure, so it is tested without Carbon loaded:
 * `CarbonChart.svelte` mounts `component` from `@carbon/charts-svelte` with `data` and `options`.
 */
import type {
	BubbleCard,
	Card,
	DistributionCard,
	NumberCard,
	PivotCard,
	SankeyCard,
	SeriesCard
} from '$lib/components/widgets/board/types';
import { formatValue } from '$lib/components/widgets/board/format';

export type Mode = 'light' | 'dark';

/** What a click on a mark drills into: the same segment and summary the LayerChart views send. */
export interface Pick {
	segment: Record<string, unknown>;
	summary: string;
}

/** A Carbon data row; `__pick` rides along so a click can find its segment. */
export type Row = Record<string, unknown> & { __pick?: Pick };

export interface CarbonSpec {
	/** The `@carbon/charts-svelte` export that draws it. */
	component: string;
	data: Row[] | Record<string, unknown>[];
	options: Record<string, unknown>;
	/** Picks for marks whose click event carries a name, not the row (radar axis, flow node, box). */
	byName: Record<string, Pick>;
}

const HEIGHT = '260px';

/** The kinds Carbon draws, by default or by `renderer: "carbon"`. */
export const CARBON_KINDS = [
	'bar',
	'stacked_bar',
	'line',
	'area',
	'pie',
	'donut',
	'scatter',
	'bubble',
	'heatmap',
	'treemap',
	'sankey',
	'radar',
	'gauge',
	'meter',
	'bullet',
	'boxplot',
	'histogram',
	'lollipop',
	'wordcloud',
	'alluvial',
	'combo'
] as const;

const finite = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);
const some = (values: number[]) => values.some((v) => finite(v) && v !== 0);

/** Share of the goal, 0–100: `progress` when the card has it, else value / target. */
export function percent(card: NumberCard): number | null {
	if (finite(card.progress)) return card.progress * 100;
	const value = card.readings[0]?.value;
	if (finite(value) && finite(card.target) && card.target !== 0) return (value / card.target) * 100;
	return null;
}

/** Why the card cannot be drawn, in plain words; null when it can. */
export function emptyText(card: Card): string | null {
	const none = 'No data for this selection';
	switch (card.kind) {
		case 'gauge':
		case 'meter':
			if (!finite((card as NumberCard).readings[0]?.value)) return none;
			return percent(card as NumberCard) === null ? 'Set a goal to draw this chart.' : null;
		case 'bullet':
			return finite((card as NumberCard).readings[0]?.value) ? null : none;
		case 'histogram':
		case 'boxplot':
			return (card as DistributionCard).groups.some((g) => g.values.length) ? null : none;
		case 'sankey':
		case 'alluvial':
			return (card as SankeyCard).links.some((l) => l.value > 0) ? null : none;
		case 'scatter':
		case 'bubble':
			return (card as BubbleCard).points.some((p) => p.x || p.y) ? null : none;
		case 'heatmap':
			return (card as PivotCard).matrix.some(some) ? null : none;
		default: {
			const series = (card as SeriesCard).series ?? [];
			return series.some((s) => some(s.values)) ? null : none;
		}
	}
}

/** One colour per group, in order, cycling through the palette. */
function colorScale(groups: string[], colors: string[]): Record<string, string> {
	const scale: Record<string, string> = {};
	[...new Set(groups)].forEach((g, i) => (scale[g] = colors[i % colors.length]));
	return scale;
}

function seriesPick(card: SeriesCard, c: number, s: number | null): Pick {
	const segment: Record<string, unknown> = {};
	const [first, second] = card.dimensions;
	if (first) segment[first] = card.keys[c] ?? null;
	if (second && s !== null) segment[second] = card.series[s]?.key ?? null;
	const multi = card.series.length > 1;
	const summary =
		s !== null && multi ? `${card.categories[c]} · ${card.series[s].name}` : card.categories[c];
	return { segment, summary };
}

/** `{ group: series, key: category, value }`, one row per value. */
function seriesRows(card: SeriesCard): Row[] {
	return card.series.flatMap((one, s) =>
		card.categories.map((category, c) => ({
			group: one.name,
			key: category,
			value: one.values[c] ?? 0,
			__pick: seriesPick(card, c, s)
		}))
	);
}

/** `{ group: category, value }` from the first series (simple bar, pie, donut). */
function categoryRows(card: SeriesCard): Row[] {
	return card.categories.map((category, c) => ({
		group: category,
		value: card.series[0]?.values[c] ?? 0,
		__pick: seriesPick(card, c, null)
	}));
}

const labels = (mapsTo: string, title?: string) => ({ mapsTo, scaleType: 'labels', title });
const linear = (mapsTo: string, title?: string, stacked = false) => ({
	mapsTo,
	scaleType: 'linear',
	title,
	...(stacked ? { stacked } : {})
});

function build(card: Card): Omit<CarbonSpec, 'options'> & {
	options: Record<string, unknown>;
	groups: string[];
} {
	const byName: Record<string, Pick> = {};
	const series = card as SeriesCard;
	const groupsOf = (rows: Row[]) => rows.map((r) => String(r.group));
	switch (card.kind) {
		case 'bar': {
			if (series.series.length <= 1) {
				const data = categoryRows(series);
				return {
					component: 'BarChartSimple',
					data,
					groups: groupsOf(data),
					byName,
					options: {
						axes: { bottom: labels('group'), left: linear('value', series.series[0]?.name) },
						legend: { enabled: false }
					}
				};
			}
			const data = seriesRows(series);
			return {
				component: 'BarChartGrouped',
				data,
				groups: groupsOf(data),
				byName,
				options: { axes: { bottom: labels('key'), left: linear('value') } }
			};
		}
		case 'stacked_bar':
		case 'line':
		case 'area':
		case 'lollipop': {
			const data = seriesRows(series);
			const stacked =
				card.kind === 'stacked_bar' || (card.kind === 'area' && series.series.length > 1);
			const component = {
				stacked_bar: 'BarChartStacked',
				line: 'LineChart',
				area: stacked ? 'StackedAreaChart' : 'AreaChart',
				lollipop: 'LollipopChart'
			}[card.kind];
			return {
				component,
				data,
				groups: groupsOf(data),
				byName,
				options: { axes: { bottom: labels('key'), left: linear('value', undefined, stacked) } }
			};
		}
		case 'pie':
		case 'donut': {
			const data = categoryRows(series);
			return {
				component: card.kind === 'pie' ? 'PieChart' : 'DonutChart',
				data,
				groups: groupsOf(data),
				byName,
				options: card.kind === 'donut' ? { donut: { center: { label: 'Total' } } } : {}
			};
		}
		case 'radar': {
			const data = seriesRows(series);
			series.categories.forEach((category, c) => (byName[category] = seriesPick(series, c, null)));
			return {
				component: 'RadarChart',
				data,
				groups: groupsOf(data),
				byName,
				options: { radar: { axes: { angle: 'key', value: 'value' } } }
			};
		}
		case 'wordcloud': {
			const name = series.series[0]?.name ?? '';
			const data = series.categories.map((word, c) => ({
				word,
				value: series.series[0]?.values[c] ?? 0,
				group: name,
				__pick: seriesPick(series, c, null)
			}));
			return {
				component: 'WordCloudChart',
				data,
				groups: [name],
				byName,
				options: { wordCloud: { fontSizeMapsTo: 'value', wordMapsTo: 'word' } }
			};
		}
		case 'combo': {
			const data = seriesRows(series);
			const isBar = (s: SeriesCard['series'][number], i: number) =>
				(s.mark ?? (i === 0 ? 'bar' : 'line')) === 'bar';
			const bars = series.series.filter(isBar).map((s) => s.name);
			const lines = series.series.filter((s, i) => !isBar(s, i)).map((s) => s.name);
			const comboChartTypes = [
				bars.length && {
					type: bars.length > 1 ? 'grouped-bar' : 'simple-bar',
					correspondingDatasets: bars
				},
				lines.length && { type: 'line', correspondingDatasets: lines }
			].filter(Boolean);
			return {
				component: 'ComboChart',
				data,
				groups: groupsOf(data),
				byName,
				options: {
					axes: { bottom: labels('key'), left: linear('value') },
					comboChartTypes
				}
			};
		}
		case 'treemap': {
			const nested = series.series.length > 1 && !!series.dimensions[1];
			const data = series.categories
				.map((name, c) => ({
					name,
					children: nested
						? series.series
								.map((one, s) => ({
									name: one.name,
									value: one.values[c] ?? 0,
									showLabel: true,
									__pick: seriesPick(series, c, s)
								}))
								.filter((leaf) => leaf.value > 0)
						: [
								{
									name,
									value: series.series[0]?.values[c] ?? 0,
									showLabel: true,
									__pick: seriesPick(series, c, null)
								}
							].filter((leaf) => leaf.value > 0)
				}))
				.filter((branch) => branch.children.length);
			return {
				component: 'TreemapChart',
				data,
				groups: data.map((d) => d.name),
				byName,
				options: {}
			};
		}
		case 'heatmap': {
			const pivot = card as PivotCard;
			const [rowField, colField] = pivot.dimensions;
			const data = pivot.rows.flatMap((row, r) =>
				pivot.columns.map((column, c) => {
					const segment: Record<string, unknown> = {};
					if (rowField) segment[rowField] = pivot.row_keys[r] ?? null;
					if (colField) segment[colField] = pivot.column_keys[c] ?? null;
					return {
						row,
						column,
						value: pivot.matrix[r]?.[c] ?? 0,
						__pick: { segment, summary: colField ? `${row} · ${column}` : row }
					};
				})
			);
			return {
				component: 'HeatmapChart',
				data,
				groups: [],
				byName,
				options: {
					axes: { bottom: labels('column'), left: labels('row') },
					heatmap: { colorLegend: { title: pivot.measure } }
				}
			};
		}
		case 'scatter':
		case 'bubble': {
			const bubble = card as BubbleCard;
			const field = bubble.dimensions[0];
			const data = bubble.points.map((p) => ({
				group: p.label,
				x: p.x,
				y: p.y,
				size: p.size ?? 1,
				__pick: { segment: field ? { [field]: p.key ?? null } : {}, summary: p.label }
			}));
			const sized = card.kind === 'bubble' && !!bubble.axes.size;
			return {
				component: sized ? 'BubbleChart' : 'ScatterChart',
				data,
				groups: groupsOf(data),
				byName,
				options: {
					axes: {
						bottom: linear('x', bubble.axes.x),
						left: linear('y', bubble.axes.y)
					},
					legend: { enabled: false },
					...(sized ? { bubble: { radiusMapsTo: 'size', radiusLabel: bubble.axes.size } } : {})
				}
			};
		}
		case 'sankey':
		case 'alluvial': {
			const flow = card as SankeyCard;
			// Carbon joins links to nodes by name, so a name used on two levels gets its field added.
			const counts = new Map<string, number>();
			for (const n of flow.nodes) counts.set(n.name, (counts.get(n.name) ?? 0) + 1);
			const names = flow.nodes.map((n) =>
				(counts.get(n.name) ?? 0) > 1 ? `${n.name} (${n.field})` : n.name
			);
			flow.nodes.forEach((n, i) => {
				byName[names[i]] = { segment: { [n.field]: n.key ?? null }, summary: n.name };
			});
			const data = flow.links.map((l) => {
				const from = flow.nodes[l.source];
				const to = flow.nodes[l.target];
				return {
					source: names[l.source],
					target: names[l.target],
					value: l.value,
					__pick: {
						segment: { [from.field]: from.key ?? null, [to.field]: to.key ?? null },
						summary: `${from.name} → ${to.name}`
					}
				};
			});
			return {
				component: 'AlluvialChart',
				data,
				groups: [],
				byName,
				options: {
					alluvial: {
						nodes: flow.nodes.map((n, i) => ({ name: names[i], category: n.field }))
					}
				}
			};
		}
		case 'gauge': {
			const num = card as NumberCard;
			const change = num.readings[0]?.change;
			const data: Row[] = [{ group: 'value', value: Math.round((percent(num) ?? 0) * 10) / 10 }];
			if (finite(change)) data.push({ group: 'delta', value: Math.round(change * 1000) / 10 });
			return {
				component: 'GaugeChart',
				data,
				groups: [],
				byName,
				options: {
					gauge: {
						type: 'semi',
						status:
							num.status === 'behind' ? 'danger' : num.status === 'on_track' ? 'success' : undefined
					}
				}
			};
		}
		case 'meter': {
			const num = card as NumberCard;
			const label = num.readings[0]?.label ?? '';
			return {
				component: 'MeterChart',
				data: [{ group: label, value: Math.min(100, Math.max(0, percent(num) ?? 0)) }],
				groups: [label],
				byName,
				options: { meter: { showLabels: true } }
			};
		}
		case 'bullet': {
			const num = card as NumberCard;
			const target = finite(num.target) ? num.target : undefined;
			const data = num.readings
				.filter((r) => finite(r.value))
				.map((r) => ({
					title: r.label,
					group: r.label,
					// Performance bands at half, four fifths and all of the goal.
					ranges: target === undefined ? undefined : [target * 0.5, target * 0.8, target],
					marker: target,
					value: r.value
				}));
			return {
				component: 'BulletChart',
				data,
				groups: groupsOf(data),
				byName,
				options: {
					axes: {
						bottom: { mapsTo: 'value', extendLinearDomainBy: 'marker' },
						left: labels('title')
					},
					legend: { enabled: false }
				}
			};
		}
		case 'boxplot':
		case 'histogram': {
			const dist = card as DistributionCard;
			const field = dist.dimensions[0];
			const data = dist.groups.flatMap((g) => {
				const pick = { segment: field ? { [field]: g.key ?? null } : {}, summary: g.name };
				byName[g.name] = pick;
				return g.values.map((value) => ({ group: g.name, value, __pick: pick }));
			});
			const groups = dist.groups.map((g) => g.name);
			return card.kind === 'boxplot'
				? {
						component: 'BoxplotChart',
						data,
						groups,
						byName,
						options: {
							axes: { bottom: labels('group'), left: linear('value', dist.measure) },
							legend: { enabled: false }
						}
					}
				: {
						component: 'HistogramChart',
						data,
						groups,
						byName,
						options: {
							axes: {
								bottom: { mapsTo: 'value', bins: 20, limitDomainToBins: true, title: dist.measure },
								left: { scaleType: 'linear', stacked: true, binned: true }
							},
							legend: { enabled: groups.length > 1 }
						}
					};
		}
		default:
			throw new Error(`Carbon cannot draw a ${card.kind} card`);
	}
}

/** Carbon's data and options for a card, themed for `mode` and coloured from `colors` in order. */
export function carbonData(card: Card, mode: Mode, colors: string[]): CarbonSpec {
	const { component, data, options, byName, groups } = build(card);
	const value = (v: unknown) =>
		typeof v === 'number'
			? formatValue(v, card.format, card.currency)
			: v == null
				? ''
				: String(v as string);
	return {
		component,
		data,
		byName,
		options: {
			...options,
			theme: mode === 'dark' ? 'g100' : 'white',
			height: HEIGHT,
			resizable: true,
			// Re-theming mid-transition makes Carbon reject interrupted transitions; motion adds little here.
			animations: false,
			toolbar: { enabled: false },
			data: { loading: false },
			color: { scale: colorScale(groups, colors) },
			tooltip: { valueFormatter: value }
		}
	};
}

/** The pick behind a Carbon click event's `datum`, whatever shape that chart type sends. */
export function pickOf(spec: CarbonSpec, datum: unknown): Pick | null {
	if (datum == null) return null;
	if (typeof datum === 'string') return spec.byName[datum] ?? null;
	const d = datum as Record<string, unknown>;
	const nested = [d, d.data, d.datum] as (Record<string, unknown> | undefined)[];
	for (const one of nested) if (one?.__pick) return one.__pick as Pick;
	for (const one of nested) {
		const name = one?.name ?? one?.group;
		if (typeof name === 'string' && spec.byName[name]) return spec.byName[name];
	}
	return null;
}
