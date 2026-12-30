<script lang="ts">
	import type { PageNode } from '$lib/dsl/types';
	import ListViewWidget from './ListViewWidget.svelte';
	import FormViewWidget from './FormViewWidget.svelte';
	import KanbanViewWidget from './KanbanViewWidget.svelte';
	import DashboardViewWidget from './DashboardViewWidget.svelte';
	import CalendarViewWidget from './CalendarViewWidget.svelte';
	import BoardViewWidget from './board/BoardViewWidget.svelte';
	import ChartBuilder from './board/builder/ChartBuilder.svelte';
	import ReportViewWidget from './report/ReportViewWidget.svelte';
	import ReportBuilderWidget from './report/ReportBuilderWidget.svelte';
	import TreeViewWidget from './tree/TreeViewWidget.svelte';
	import GanttViewWidget from './gantt/GanttViewWidget.svelte';
	import MapViewWidget from './map/MapViewWidget.svelte';
	import NetMapViewWidget from './netmap/NetMapViewWidget.svelte';
	import FallbackWidget from './FallbackWidget.svelte';

	let { node }: { node: PageNode } = $props();

	const viewType = $derived(
		typeof node.viewType === 'string'
			? node.viewType
			: typeof node.view_type === 'string'
				? node.view_type
				: 'list'
	);
</script>

{#if viewType === 'list'}
	<ListViewWidget {node} />
{:else if viewType === 'pivot' || viewType === 'graph'}
	<ReportViewWidget {node} />
{:else if viewType === 'report_builder'}
	<ReportBuilderWidget {node} />
{:else if viewType === 'tree'}
	<TreeViewWidget {node} />
{:else if viewType === 'gantt'}
	<GanttViewWidget {node} />
{:else if viewType === 'map'}
	<MapViewWidget {node} />
{:else if viewType === 'netmap'}
	<NetMapViewWidget {node} />
{:else if viewType === 'form'}
	<FormViewWidget {node} />
{:else if viewType === 'kanban'}
	<KanbanViewWidget {node} />
{:else if viewType === 'dashboard'}
	<DashboardViewWidget {node} />
{:else if viewType === 'calendar'}
	<CalendarViewWidget {node} />
{:else if viewType === 'board'}
	<BoardViewWidget {node} />
{:else if viewType === 'chart_builder'}
	<ChartBuilder {node} />
{:else}
	<FallbackWidget {node} />
{/if}
