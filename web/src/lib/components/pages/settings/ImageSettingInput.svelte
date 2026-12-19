<script lang="ts">
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { Button } from '$lib/components/ui/button';
	import { shrinkToDataUrl } from './shrinkImage';

	let {
		label,
		value,
		disabled = false,
		onchange
	}: {
		label: string;
		/** An image: a data URL, a path on this server or a web address. Blank for none. */
		value: string;
		disabled?: boolean;
		onchange: (next: string) => void;
	} = $props();

	let input = $state<HTMLInputElement | null>(null);
	let error = $state('');

	async function accept(file: File | undefined) {
		if (!file) return;
		error = '';
		try {
			onchange(await shrinkToDataUrl(file));
		} catch {
			error = 'Choose a picture file (PNG, JPEG, WebP, GIF, SVG or ICO).';
		} finally {
			if (input) input.value = '';
		}
	}
</script>

<div class="flex items-center gap-3">
	{#if value}
		<img
			src={value}
			alt="{label} preview"
			class="size-20 rounded-md border border-border object-contain p-1"
		/>
	{/if}
	<div class="flex flex-wrap gap-2">
		<Button type="button" size="sm" variant="outline" {disabled} onclick={() => input?.click()}>
			<AppIcon name="image" />
			{value ? 'Replace image' : 'Choose image'}
		</Button>
		{#if value}
			<Button type="button" size="sm" variant="ghost" {disabled} onclick={() => onchange('')}>
				Remove
			</Button>
		{/if}
	</div>
	<input
		bind:this={input}
		type="file"
		accept="image/png,image/jpeg,image/webp,image/gif,image/svg+xml,.ico"
		class="sr-only"
		tabindex="-1"
		aria-label={label}
		onchange={(event) => void accept(event.currentTarget.files?.[0])}
	/>
</div>
{#if error}
	<p class="text-xs text-destructive" role="alert">{error}</p>
{/if}
