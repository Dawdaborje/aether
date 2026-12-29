<script lang="ts">
	import type { BlockHost } from './BlockList.svelte';
	import BlockLogo from './BlockLogo.svelte';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { remembered } from './safe';
	import type { Block } from './tree';

	/** A small form of a block page: text boxes and one button that calls `function` with what was typed. */
	let { block, host }: { block: Block; host: BlockHost } = $props();

	interface Field {
		name: string;
		label: string;
		type?: string;
		placeholder?: string;
		/** Filled in with what the page kept in this browser under this name. */
		remember?: string;
		/** For a `choice`: one of these, the first unless another is picked. */
		options?: { value: string; label: string; logo?: string }[];
	}
	const fields = $derived(Array.isArray(block.fields) ? (block.fields as Field[]) : []);
	const uid = $props.id();
	let busy = $state(false);
	let error = $state<string | null>(null);

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (busy) return;
		busy = true;
		const typed = Object.fromEntries(new FormData(event.currentTarget as HTMLFormElement));
		error = await host.send(String(block.function ?? ''), typed);
		busy = false;
	}
</script>

<form onsubmit={submit} aria-busy={busy}>
	{#each fields as field (field.name)}
		{#if field.type === 'choice'}
			<fieldset>
				<legend>{field.label}</legend>
				{#each field.options ?? [] as option, at (option.value)}
					<label class="option">
						<input type="radio" name={field.name} value={option.value} checked={at === 0} />
						<BlockLogo name={option.logo} />
						{option.label}
					</label>
				{/each}
			</fieldset>
		{:else if field.type === 'check'}
			<label class="tick"><input type="checkbox" name={field.name} />{field.label}</label>
		{:else}
			<label for="{uid}-{field.name}">{field.label}</label>
			<input
				id="{uid}-{field.name}"
				name={field.name}
				type={field.type === 'tel' ? 'tel' : 'text'}
				value={host.edit ? undefined : remembered(field.remember)}
				onfocus={(event) => field.remember && event.currentTarget.select()}
				autocapitalize={field.type === 'code' ? 'characters' : undefined}
				autocomplete={field.type === 'tel' ? 'tel' : 'off'}
				spellcheck={field.type === 'code' ? false : undefined}
				required={field.type === 'code'}
				maxlength="200"
				placeholder={field.placeholder}
				aria-describedby={error ? `${uid}-error` : undefined}
			/>
		{/if}
	{/each}
	{#if error}<p id="{uid}-error" role="alert">{error}</p>{/if}
	<button disabled={busy}
		>{#if !busy}<BlockLogo name={block.logo} /><AppIcon
				name={String(block.icon ?? '')}
				class="size-5"
			/>{/if}{busy ? 'Loading…' : String(block.button ?? 'OK')}</button
	>
</form>

<style>
	form {
		display: flex;
		flex-direction: column;
		gap: 0.5rem;
	}
	label {
		font-size: 0.9rem;
		font-weight: 600;
	}
	input {
		min-height: 3.4rem;
		padding: 0.85rem 1.25rem;
		border: 1px solid color-mix(in srgb, currentColor 45%, transparent);
		border-radius: calc(var(--b-radius) * 2.5);
		background: transparent;
		color: inherit;
		/* Under 16px an iPhone zooms in on the box. */
		font-size: 1.1rem;
	}
	fieldset {
		display: flex;
		flex-direction: column;
		margin: 0 0 0.5rem;
		padding: 0;
		border: 1px solid color-mix(in srgb, currentColor 25%, transparent);
		border-radius: var(--b-radius);
		overflow: hidden;
	}
	legend {
		float: left;
		width: 100%;
		padding: 0.7rem 0.95rem;
		font-size: 0.9rem;
		font-weight: 600;
	}
	.option {
		display: flex;
		clear: both;
		align-items: center;
		gap: 0.7rem;
		min-height: 3rem;
		padding: 0 0.95rem;
		border-top: 1px solid color-mix(in srgb, currentColor 15%, transparent);
		font-size: 1rem;
		cursor: pointer;
		&:has(:checked) {
			background: color-mix(in srgb, var(--b-accent) 9%, transparent);
		}
		&:has(:focus-visible) {
			outline: 3px solid var(--b-accent);
			outline-offset: -3px;
		}
	}
	.tick {
		display: flex;
		align-items: center;
		gap: 0.7rem;
		min-height: 2.75rem;
		cursor: pointer;
	}
	input:is([type='radio'], [type='checkbox']) {
		width: 1.2rem;
		height: 1.2rem;
		min-height: 0;
		margin: 0;
		padding: 0;
		/* The app's own look for boxes takes the dot away. */
		appearance: auto;
		color-scheme: light;
		accent-color: var(--b-accent);
	}
	button {
		display: flex;
		align-items: center;
		justify-content: center;
		gap: 0.6rem;
		min-height: 2.75rem;
		margin-top: 0.25rem;
		border: 0;
		border-radius: calc(var(--b-radius) * 2.5);
		background: var(--b-accent);
		color: var(--b-on-accent);
		font-weight: 600;
		cursor: pointer;
		&:disabled {
			opacity: 0.6;
			cursor: default;
		}
	}
	p {
		margin: 0;
		padding: 0.6rem;
		border-radius: var(--b-radius);
		background: #fee2e2;
		color: #7f1d1d;
	}
	input:focus-visible,
	button:focus-visible {
		outline: 3px solid var(--b-accent);
		outline-offset: 2px;
	}

	/* Tighter on a phone, see BlockPage. */
	@media (max-width: 30rem) {
		form {
			gap: 0.25rem;
		}
		input:not([type='radio'], [type='checkbox']) {
			min-height: 2.75rem;
			padding-block: 0.5rem;
		}
	}
</style>
