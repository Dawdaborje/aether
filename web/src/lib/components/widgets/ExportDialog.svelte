<script lang="ts">
	import { apiFetch } from '$lib/api/client';
	import * as Dialog from '$lib/components/ui/dialog';
	import { Button } from '$lib/components/ui/button';
	import { NativeSelect } from '$lib/components/ui/native-select';
	import { callPlugin } from '$lib/pages/pageContext.svelte';

	/**
	 * Download the records of `model` the person may read, through the kernel's exporter
	 * (`kernel.export_*`). A large export is written in the background and waited for here.
	 */
	let {
		open = $bindable(false),
		plugin,
		model
	}: { open?: boolean; plugin: string; model: string } = $props();

	type Export = {
		job: string;
		status?: string;
		download?: string | null;
		rows?: number;
		format?: string;
		error?: string | null;
	};

	let format = $state('csv');
	/** A locale that writes the way the option shows; empty keeps the stored values. */
	let locale = $state('');
	let done = $state<Export | null>(null);
	let busy = $state(false);
	let problem = $state<string | null>(null);

	$effect(() => {
		if (!open) return;
		done = problem = null;
	});

	async function call(op: string, payload: Record<string, unknown>) {
		const result = await callPlugin(plugin, `kernel.export_${op}`, payload);
		if (!result.ok) throw new Error(result.error ?? 'The export failed.');
		return result.data as Export;
	}

	// Fetched rather than navigated to, so a refusal for want of a recent code asks for it.
	async function save(href: string) {
		problem = null;
		const response = await apiFetch(href);
		if (!response.ok) {
			const body = await response.json().catch(() => null);
			problem = body?.error ?? 'The download failed.';
			return;
		}
		const url = URL.createObjectURL(await response.blob());
		const disposition = response.headers.get('content-disposition') ?? '';
		const name = /filename="([^"]+)"/.exec(disposition)?.[1] ?? 'export';
		Object.assign(document.createElement('a'), { href: url, download: name }).click();
		setTimeout(() => URL.revokeObjectURL(url), 60_000);
	}

	async function start() {
		busy = true;
		done = problem = null;
		try {
			let answer = await call('run', {
				model,
				format,
				...(format === 'csv' && locale ? { locale } : {})
			});
			const job = answer.job;
			// Closing the dialog stops the waiting; the export still finishes.
			while (open && (answer.status === 'queued' || answer.status === 'running')) {
				await new Promise((r) => setTimeout(r, 1000));
				answer = await call('status', { job });
			}
			if (answer.status === 'failed') throw new Error(answer.error ?? 'The export failed.');
			if (!open || !answer.download) return;
			done = answer;
			await save(answer.download);
		} catch (e) {
			problem = (e as Error).message;
		} finally {
			busy = false;
		}
	}
</script>

<Dialog.Root bind:open>
	<Dialog.Content class="sm:max-w-md">
		<Dialog.Header>
			<Dialog.Title>Export {model.replaceAll('_', ' ')}</Dialog.Title>
			<Dialog.Description>
				Every record you can see goes into the file, not only the ones on this page or matching the
				search.
			</Dialog.Description>
		</Dialog.Header>

		<div class="space-y-3 text-sm">
			<label class="flex items-center justify-between gap-2">
				<span>File type</span>
				<NativeSelect size="sm" bind:value={format}>
					<option value="csv">CSV</option>
					<option value="xlsx">Excel</option>
					<option value="json">JSON</option>
					<option value="pdf">PDF</option>
				</NativeSelect>
			</label>
			{#if format === 'csv'}
				<label class="flex items-center justify-between gap-2">
					<span>Numbers and dates</span>
					<NativeSelect size="sm" bind:value={locale}>
						<option value="">1234.50, 2026-12-31</option>
						<option value="en-US">1234.50, 12/31/2026</option>
						<option value="en-GB">1234.50, 31/12/2026</option>
						<option value="de">1234,50, 31/12/2026</option>
						<option value="sv">1234,50, 2026/12/31</option>
						<option value="ja">1234.50, 2026/12/31</option>
					</NativeSelect>
				</label>
			{/if}

			{#if busy}
				<p role="status" class="text-muted-foreground">Writing the file…</p>
			{:else if done?.download}
				<p role="status">
					{done.rows} rows{done.format && done.format !== format
						? `, as ${done.format} because there are too many for ${format}`
						: ''}.
					<button type="button" class="underline" onclick={() => save(done!.download!)}>
						Download again
					</button>
				</p>
			{/if}
			{#if problem}
				<p role="alert" class="text-destructive">{problem}</p>
			{/if}
		</div>

		<Dialog.Footer>
			<Button variant="outline" onclick={() => (open = false)}>Close</Button>
			<Button disabled={busy} onclick={start}>Download</Button>
		</Dialog.Footer>
	</Dialog.Content>
</Dialog.Root>
