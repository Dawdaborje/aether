<script lang="ts">
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { defaultIcons } from '$lib/icons';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import * as Popover from '$lib/components/ui/popover';
	import { Textarea } from '$lib/components/ui/textarea';
	import SvgIcon from './SvgIcon.svelte';

	/** Choose one of Aether's icons, or bring an SVG. Either way the value is SVG markup; the server checks it on saving. */
	let { value = $bindable(''), label }: { value?: string; label: string } = $props();

	const MOST = 32 * 1024;
	let open = $state(false);
	let query = $state('');
	let own = $state('');
	let error = $state('');
	let file = $state<HTMLInputElement | null>(null);
	const names = Object.keys(defaultIcons);
	const found = $derived(
		names.filter((name) => name.includes(query.trim().toLowerCase().replaceAll(' ', '-')))
	);

	function use(svg: string) {
		const markup = svg.replace(/<!--[\s\S]*?-->/g, '').trim();
		const root = new DOMParser().parseFromString(markup, 'image/svg+xml').documentElement;
		if (markup.length > MOST) error = 'The icon is larger than 32 KB.';
		else if (root.localName !== 'svg' || !root.hasAttribute('viewBox'))
			error = 'That is not an SVG with a viewBox.';
		else {
			value = markup;
			own = error = '';
			open = false;
		}
	}
</script>

<Popover.Root bind:open>
	<Popover.Trigger>
		{#snippet child({ props })}
			<Button
				{...props}
				type="button"
				variant="outline"
				size="icon"
				aria-label={label}
				title={label}
			>
				{#if value}<SvgIcon svg={value} class="size-5" />{:else}<AppIcon name="image" />{/if}
			</Button>
		{/snippet}
	</Popover.Trigger>
	<Popover.Content
		class="max-h-(--bits-popover-content-available-height) w-80 space-y-3 overflow-y-auto p-3"
		align="start"
	>
		<Input type="search" bind:value={query} placeholder="Search icons" aria-label="Search icons" />
		<div class="grid max-h-48 grid-cols-8 gap-1 overflow-y-auto">
			{#each found as name (name)}
				<button
					type="button"
					class="flex size-8 items-center justify-center rounded hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
					aria-label={name}
					title={name}
					onclick={(event) => use(event.currentTarget.querySelector('svg')?.outerHTML ?? '')}
				>
					<AppIcon {name} />
				</button>
			{:else}
				<p class="col-span-8 text-sm text-muted-foreground">No icon is called that.</p>
			{/each}
		</div>
		<div class="space-y-2 border-t border-border pt-3">
			<p class="text-sm font-medium">Your own icon</p>
			<Textarea
				bind:value={own}
				rows={2}
				class="max-h-24 font-mono text-xs"
				placeholder="<svg viewBox=&quot;0 0 24 24&quot;>…"
				aria-label="SVG code"
			/>
			{#if error}<p class="text-xs text-destructive" role="alert">{error}</p>{/if}
			<div class="flex flex-wrap gap-2">
				<Button type="button" size="sm" disabled={!own.trim()} onclick={() => use(own)}
					>Use this</Button
				>
				<Button type="button" size="sm" variant="outline" onclick={() => file?.click()}
					>Choose a file</Button
				>
				{#if value}
					<Button
						type="button"
						size="sm"
						variant="ghost"
						onclick={() => {
							value = '';
							open = false;
						}}>No icon</Button
					>
				{/if}
			</div>
			<p class="text-xs text-muted-foreground">Plain shapes, drawn in one colour.</p>
			<input
				bind:this={file}
				type="file"
				accept="image/svg+xml,.svg"
				class="sr-only"
				tabindex="-1"
				aria-label="SVG file"
				onchange={async (event) => {
					const chosen = event.currentTarget.files?.[0];
					event.currentTarget.value = '';
					if (chosen) use(await chosen.text());
				}}
			/>
		</div>
	</Popover.Content>
</Popover.Root>
