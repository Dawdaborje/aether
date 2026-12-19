<script lang="ts">
	import * as Dialog from '$lib/components/ui/dialog';
	import { Button } from '$lib/components/ui/button';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { NativeSelect } from '$lib/components/ui/native-select';
	import { uploadMedia } from '$lib/media/api';
	import { callPlugin } from '$lib/pages/pageContext.svelte';

	/**
	 * Import a CSV or XLSX file into `model`, through the kernel's importer (`kernel.import_*`):
	 * upload, a dry run that guesses which column is which field, fix the mapping and check again,
	 * then import for real, with undo. Every row is written as the person, under the model's rules.
	 */
	let {
		open = $bindable(false),
		plugin,
		model,
		onDone
	}: { open?: boolean; plugin: string; model: string; onDone?: () => void } = $props();

	type Field = {
		name: string;
		label?: string;
		required: boolean;
		target?: string | null;
		title_field?: string | null;
	};
	type Job = {
		status: string;
		mode: string;
		error?: string | null;
		headers?: string[];
		mapping_used?: { columns?: Record<string, string | null>; key?: string[] } & Record<
			string,
			unknown
		>;
		guessed?: { missing_required?: string[] };
		total_rows?: number;
		processed?: number;
		created?: number;
		updated?: number;
		unchanged?: number;
		errors?: number;
	};
	type RowError = { row: number; message?: string };

	let fields = $state<Field[]>([]);
	let template = $state('');
	let mediaKey = $state<string | null>(null);
	let job = $state<Job | null>(null);
	let jobId = $state<string | null>(null);
	let columns = $state<Record<string, string>>({});
	let key = $state('');
	let rowErrors = $state<RowError[]>([]);
	let busy = $state(false);
	let problem = $state<string | null>(null);

	const running = $derived(job !== null && ['queued', 'running', 'undoing'].includes(job.status));
	const finishedRun = $derived(job?.mode === 'run' && job.status === 'done');
	const checked = $derived(job?.mode === 'dry_run' && job.status === 'done');
	const mappedFields = $derived(Object.values(columns).filter(Boolean));
	/** Link columns hold names, not record ids: find each linked record by its title field. */
	const linkBy = $derived(
		Object.fromEntries(
			fields
				.filter((f) => f.title_field && mappedFields.includes(f.name))
				.map((f) => [f.name, f.title_field!])
		)
	);
	const missing = $derived(
		fields.filter((f) => f.required && !mappedFields.includes(f.name)).map((f) => f.label ?? f.name)
	);

	async function call(op: string, payload: Record<string, unknown>) {
		const result = await callPlugin(plugin, `kernel.import_${op}`, payload);
		if (!result.ok) throw new Error(result.error ?? 'The import failed.');
		return result.data as Record<string, unknown>;
	}

	function reset() {
		mediaKey = job = jobId = problem = null;
		columns = {};
		key = '';
		rowErrors = [];
	}

	$effect(() => {
		if (!open) return;
		reset();
		fileName = '';
		void call('templates', { model })
			.then((data) => {
				fields = (data.fields as Field[]) ?? [];
				template = String(data.csv ?? '');
			})
			.catch((e: Error) => (problem = e.message));
	});

	async function attempt(work: () => Promise<void>) {
		busy = true;
		problem = null;
		try {
			await work();
		} catch (e) {
			problem = (e as Error).message;
		} finally {
			busy = false;
		}
	}

	/** Start a job and follow it until it ends. Without a mapping the kernel guesses one. */
	async function start(mode: 'dry_run' | 'run', mapping?: Record<string, unknown>) {
		const data = await call('start', { model, media_key: mediaKey, mode, mapping });
		jobId = String(data.job);
		await follow();
	}

	async function follow() {
		for (;;) {
			job = (await call('status', { job: jobId })) as Job;
			if (!running) break;
			await new Promise((r) => setTimeout(r, 1000));
		}
		if (job.status === 'failed') throw new Error(job.error ?? 'The import failed.');
		if (job.mapping_used?.columns && Object.keys(columns).length === 0) {
			columns = Object.fromEntries(
				Object.entries(job.mapping_used.columns).map(([h, f]) => [h, f ?? ''])
			);
			key = job.mapping_used.key?.[0] ?? '';
		}
		rowErrors = job.errors
			? (((await call('result', { job: jobId, only_errors: true, limit: 50 })).rows ??
					[]) as RowError[])
			: [];
		if (job.mode === 'run') onDone?.();
	}

	function mapping(): Record<string, unknown> {
		const cols = Object.fromEntries(Object.entries(columns).map(([h, f]) => [h, f || null]));
		const link_by = { ...(job?.mapping_used?.link_by as Record<string, string>), ...linkBy };
		for (const field of Object.keys(link_by))
			if (!mappedFields.includes(field)) delete link_by[field];
		return { ...job?.mapping_used, columns: cols, key: key ? [key] : [], link_by };
	}

	let input = $state<HTMLInputElement | null>(null);
	let dragging = $state(false);
	let fileName = $state('');

	function pick(file: File | null | undefined) {
		if (!file || busy || running) return;
		fileName = file.name;
		reset();
		void attempt(async () => {
			mediaKey = (await uploadMedia(file)).key;
			await start('dry_run');
			// The kernel's guess finds links by id; check again finding them by name.
			if (Object.keys(linkBy).length > 0) await start('dry_run', mapping());
		});
	}

	function downloadTemplate() {
		const url = URL.createObjectURL(new Blob([template], { type: 'text/csv' }));
		const a = Object.assign(document.createElement('a'), { href: url, download: `${model}.csv` });
		a.click();
		URL.revokeObjectURL(url);
	}

	const labelOf = (name: string) => fields.find((f) => f.name === name)?.label ?? name;
</script>

<Dialog.Root bind:open>
	<Dialog.Content class="max-h-[90vh] overflow-y-auto sm:max-w-2xl">
		<Dialog.Header>
			<Dialog.Title>Import {model.replaceAll('_', ' ')}</Dialog.Title>
			<Dialog.Description>
				Upload a CSV or Excel file. Nothing is saved until you press Import; first you see what
				would happen.
			</Dialog.Description>
		</Dialog.Header>

		<div class="space-y-4 text-sm">
			<div class="flex flex-col items-start gap-2">
				<button
					type="button"
					disabled={busy || running}
					class="flex w-full items-center justify-center gap-2 rounded-md border border-dashed px-3 py-6 text-muted-foreground transition hover:bg-accent focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-60 {dragging
						? 'border-primary bg-accent'
						: 'border-border'}"
					ondragover={(event) => {
						event.preventDefault();
						dragging = true;
					}}
					ondragleave={() => (dragging = false)}
					ondrop={(event) => {
						event.preventDefault();
						dragging = false;
						pick(event.dataTransfer?.files[0]);
					}}
					onclick={() => input?.click()}
				>
					<AppIcon name="attachment" class="size-4" />
					{fileName || 'Choose a CSV or Excel file, or drop it here'}
				</button>
				<input
					bind:this={input}
					type="file"
					class="sr-only"
					tabindex="-1"
					accept=".csv,.xlsx,text/csv,application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
					aria-label="File to import"
					disabled={busy || running}
					onchange={(event) => pick(event.currentTarget.files?.[0])}
				/>
				{#if template}
					<Button size="sm" variant="ghost" onclick={downloadTemplate}>Download a template</Button>
				{/if}
			</div>

			{#if busy || running}
				<p role="status" class="text-muted-foreground">
					Working… {job?.processed ?? 0}{job?.total_rows ? ` of ${job.total_rows}` : ''} rows
				</p>
			{/if}

			{#if job?.headers && Object.keys(columns).length > 0 && !finishedRun && job.status !== 'undone'}
				<table class="w-full">
					<thead class="text-left text-muted-foreground">
						<tr
							><th class="py-1 font-normal">Column in your file</th><th class="font-normal"
								>Goes into</th
							></tr
						>
					</thead>
					<tbody>
						{#each job.headers as header (header)}
							<tr>
								<td class="py-1 pr-2">{header}</td>
								<td>
									<NativeSelect
										size="sm"
										aria-label={`Field for ${header}`}
										bind:value={columns[header]}
									>
										<option value="">Don't import</option>
										{#each fields as field (field.name)}
											<option
												value={field.name}
												disabled={field.name !== columns[header] &&
													mappedFields.includes(field.name)}
											>
												{field.label ?? field.name}{field.required ? ' *' : ''}
											</option>
										{/each}
									</NativeSelect>
								</td>
							</tr>
						{/each}
					</tbody>
				</table>

				<label class="flex flex-wrap items-center gap-2">
					<span>Update existing records that match on</span>
					<NativeSelect size="sm" bind:value={key}>
						<option value="">Nothing (always create new records)</option>
						{#each mappedFields as field (field)}
							<option value={field}>{labelOf(field)}</option>
						{/each}
					</NativeSelect>
				</label>

				{#if Object.keys(linkBy).length > 0}
					<p class="text-muted-foreground">
						Linked records are found by name:
						{Object.entries(linkBy)
							.map(([field, by]) => `${labelOf(field)} by ${by.replaceAll('_', ' ')}`)
							.join(', ')}.
					</p>
				{/if}
				{#if missing.length > 0}
					<p class="text-destructive">Required and not in the file: {missing.join(', ')}.</p>
				{/if}
			{/if}

			{#if job && job.status !== 'failed' && !running}
				<p role="status">
					{job.mode === 'dry_run'
						? 'If you import:'
						: job.status === 'undone'
							? 'Undone.'
							: 'Imported:'}
					{job.created ?? 0} new, {job.updated ?? 0} updated, {job.unchanged ?? 0} unchanged,
					<span class={job.errors ? 'text-destructive' : ''}>{job.errors ?? 0} with errors</span>.
				</p>
				{#if rowErrors.length > 0}
					<ul class="max-h-48 space-y-1 overflow-y-auto rounded-md border border-border p-2">
						{#each rowErrors as error (error.row)}
							<li><span class="text-muted-foreground">Row {error.row}:</span> {error.message}</li>
						{/each}
					</ul>
				{/if}
			{/if}

			{#if problem}
				<p role="alert" class="text-destructive">{problem}</p>
			{/if}
		</div>

		<Dialog.Footer>
			{#if finishedRun}
				<Button
					variant="outline"
					disabled={busy || running}
					onclick={() =>
						attempt(async () => {
							await call('undo', { job: jobId });
							await follow();
						})}
				>
					Undo this import
				</Button>
				<Button onclick={() => (open = false)}>Close</Button>
			{:else if mediaKey && job && job.status !== 'undone'}
				<Button
					variant="outline"
					disabled={busy || running}
					onclick={() => attempt(() => start('dry_run', mapping()))}
				>
					Check again
				</Button>
				<Button
					disabled={busy || running || !checked || missing.length > 0}
					onclick={() => attempt(() => start('run', mapping()))}
				>
					Import
				</Button>
			{/if}
		</Dialog.Footer>
	</Dialog.Content>
</Dialog.Root>
