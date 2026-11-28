<script lang="ts">
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { Label } from '$lib/components/ui/label';
	import { DetailSkeleton } from '$lib/components/ui/skeleton';
	import { reportError } from '$lib/errors/report';
	import { createMutation, useQueryClient } from '@tanstack/svelte-query';
	import { OverlayRefused, fetchPages, type CustomizablePage } from '$lib/customize/overlaysApi';
	import {
		createHook,
		fetchHook,
		fetchHooks,
		previewHook,
		saveHook,
		starter,
		switchHook,
		type Hook,
		type HookEvent,
		type HookLanguage,
		type HookPreview,
		type HookRun,
		type HookVersion
	} from '$lib/customize/hooksApi';

	/**
	 * Settings → Save hooks: scripts that run when this organization's records are saved
	 * (docs/architecture/customization.md, "Hooks"). Needs `ui.customize` and `hook.manage`; the
	 * server checks both on every call, and checks each script before it is kept.
	 */

	const client = useQueryClient();
	// After create, save or switch, the hook lists are fetched again.
	const refetchHooks = () => client.invalidateQueries({ queryKey: ['hooks'] });
	const createMutationHook = createMutation(() => ({
		mutationFn: createHook,
		onSettled: refetchHooks
	}));
	const saveMutation = createMutation(() => ({
		mutationFn: (input: { id: string; changes: Parameters<typeof saveHook>[1] }) =>
			saveHook(input.id, input.changes),
		onSettled: refetchHooks
	}));
	const switchMutation = createMutation(() => ({
		mutationFn: (input: { id: string; on: boolean; reason: string }) =>
			switchHook(input.id, input.on, input.reason),
		onSettled: refetchHooks
	}));

	let hooks = $state<Hook[]>([]);
	let approvable = $state<string[]>([]);
	let errorLimit = $state(5);
	let models = $state<{ id: string; label: string }[]>([]);
	let loading = $state(true);
	let error = $state('');
	let notice = $state('');
	let busy = $state(false);

	// The hook being edited (null: none), or a new one when `isNew`.
	let isNew = $state(false);
	let selected = $state<Hook | null>(null);
	let versions = $state<HookVersion[]>([]);
	let runs = $state<HookRun[]>([]);
	let label = $state('');
	let model = $state('');
	let event = $state<HookEvent>('before_save');
	let language = $state<HookLanguage>('rhai');
	let source = $state('');
	let capabilities = $state<string[]>([]);
	let reason = $state('');
	// Trying the script on a sample record (nothing is saved).
	let sample = $state('{\n  \n}');
	let sampleRoles = $state('');
	let sampleNew = $state(true);
	let tried = $state<HookPreview | null>(null);

	const modelLabel = (id: string) => models.find((m) => m.id === id)?.label ?? id;

	function explain(err: unknown): string {
		if (err instanceof OverlayRefused) {
			return err.problems.map((p) => `${p.path}: ${p.message}`).join('\n');
		}
		return err instanceof Error ? err.message : String(err);
	}

	async function load() {
		loading = true;
		error = '';
		try {
			// Fresh every time: the editor below works on its own copy of a hook.
			const [list, pages] = await Promise.all([
				client.fetchQuery({ queryKey: ['hooks', 'list'], queryFn: fetchHooks, staleTime: 0 }),
				client.fetchQuery({ queryKey: ['overlays', 'pages'], queryFn: fetchPages, staleTime: 0 })
			]);
			hooks = list.hooks;
			approvable = list.capabilities;
			errorLimit = list.error_limit;
			// A model is offered once, named by the first page that shows it.
			const seen: Record<string, string> = {};
			for (const p of pages as CustomizablePage[]) seen[p.model] ??= `${p.title} (${p.plugin})`;
			models = Object.entries(seen).map(([id, name]) => ({ id, label: name }));
		} catch (err) {
			error = reportError(err, 'The hooks could not be loaded.');
		} finally {
			loading = false;
		}
	}

	$effect(() => {
		load();
	});

	function startNew() {
		isNew = true;
		selected = null;
		versions = [];
		runs = [];
		label = '';
		model = models[0]?.id ?? '';
		event = 'before_save';
		language = 'rhai';
		source = starter(event, language);
		capabilities = [];
		reason = '';
		notice = '';
		error = '';
	}

	async function open(hook: Hook) {
		isNew = false;
		error = '';
		notice = '';
		try {
			const found = await client.fetchQuery({
				queryKey: ['hooks', 'detail', hook.id],
				queryFn: () => fetchHook(hook.id),
				staleTime: 0
			});
			selected = found.hook;
			versions = found.versions;
			runs = found.runs;
			label = found.hook.label;
			model = found.hook.model;
			event = found.hook.event;
			language = found.hook.language;
			source = found.hook.source ?? '';
			capabilities = [...found.hook.capabilities];
			reason = '';
		} catch (err) {
			error = explain(err);
		}
	}

	function toggleCapability(cap: string, on: boolean) {
		capabilities = on ? [...capabilities, cap] : capabilities.filter((c) => c !== cap);
	}

	async function save() {
		busy = true;
		error = '';
		notice = '';
		try {
			if (isNew) {
				const id = await createMutationHook.mutateAsync({
					label,
					model,
					event,
					language,
					source,
					capabilities
				});
				notice = 'Saved. A new hook starts disabled: enable it when you are ready.';
				await load();
				const made = hooks.find((h) => h.id === id);
				if (made) await open(made);
			} else if (selected) {
				const version = await saveMutation.mutateAsync({
					id: selected.id,
					changes: { label, source, capabilities, reason }
				});
				notice = `Saved as version ${version}.`;
				await load();
				await open(selected);
			}
		} catch (err) {
			error = explain(err);
		} finally {
			busy = false;
		}
	}

	async function tryIt() {
		error = '';
		tried = null;
		let record: Record<string, unknown>;
		try {
			const parsed: unknown = JSON.parse(sample);
			if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) throw new Error();
			record = parsed as Record<string, unknown>;
		} catch {
			error = 'The sample record must be a JSON object, like { "discount": 40 }.';
			return;
		}
		busy = true;
		try {
			tried = await previewHook({
				event,
				language,
				source,
				record,
				is_new: sampleNew,
				roles: sampleRoles
					.split(',')
					.map((role) => role.trim())
					.filter(Boolean)
			});
		} catch (err) {
			error = explain(err);
		} finally {
			busy = false;
		}
	}

	async function toggle(on: boolean) {
		if (!selected) return;
		busy = true;
		error = '';
		try {
			await switchMutation.mutateAsync({ id: selected.id, on, reason });
			notice = on ? 'Enabled: it runs on the next save.' : 'Disabled.';
			await load();
			await open(selected);
		} catch (err) {
			error = explain(err);
		} finally {
			busy = false;
		}
	}
</script>

<svelte:head><title>Save hooks</title></svelte:head>

<div class="space-y-6">
	<header class="space-y-1">
		<h1 class="text-2xl font-light tracking-tight">Save hooks</h1>
		<p class="text-sm text-muted-foreground">
			Scripts that run when this organization's records are saved. A hook runs as the person saving,
			can read only its own model, and can refuse the save or fill in values. After
			{errorLimit} errors in a row it is switched off.
		</p>
	</header>

	{#if error}
		<p
			role="alert"
			class="border-l-4 border-destructive bg-field px-3 py-2 text-sm whitespace-pre-line"
		>
			{error}
		</p>
	{/if}
	{#if notice}
		<p role="status" class="text-sm text-muted-foreground">{notice}</p>
	{/if}

	{#if loading}
		<DetailSkeleton />
	{:else}
		<div class="grid gap-6 lg:grid-cols-[18rem_minmax(0,1fr)]">
			<section aria-label="Hooks" class="space-y-2">
				<Button size="sm" onclick={startNew} disabled={models.length === 0}>New hook</Button>
				{#if models.length === 0}
					<p class="text-sm text-muted-foreground">No installed plugin shows a model yet.</p>
				{/if}
				<ul class="space-y-1">
					{#each hooks as hook (hook.id)}
						<li>
							<button
								type="button"
								class="w-full rounded-sm px-3 py-2 text-left text-sm hover:bg-muted {selected?.id ===
								hook.id
									? 'bg-accent'
									: ''}"
								onclick={() => open(hook)}
							>
								<span class="block font-medium">{hook.label}</span>
								<span class="block text-xs text-muted-foreground">
									{hook.event} · {modelLabel(hook.model)} ·
									{hook.enabled
										? 'on'
										: hook.disabled_reason
											? `off: ${hook.disabled_reason}`
											: 'off'}
								</span>
							</button>
						</li>
					{:else}
						<li class="px-3 py-2 text-sm text-muted-foreground">No hooks yet.</li>
					{/each}
				</ul>
			</section>

			{#if isNew || selected}
				<section aria-label="Hook" class="space-y-4">
					<div class="grid gap-4 sm:grid-cols-2">
						<div class="space-y-1">
							<Label for="hook-label">Name</Label>
							<Input id="hook-label" bind:value={label} maxlength={80} />
						</div>
						<div class="space-y-1">
							<Label for="hook-model">Model</Label>
							<select
								id="hook-model"
								class="h-9 w-full rounded-md border border-input bg-background px-2 text-sm"
								bind:value={model}
								disabled={!isNew}
							>
								{#each models as option (option.id)}
									<option value={option.id}>{option.label}</option>
								{/each}
							</select>
						</div>
						<div class="space-y-1">
							<Label for="hook-event">When</Label>
							<select
								id="hook-event"
								class="h-9 w-full rounded-md border border-input bg-background px-2 text-sm"
								bind:value={event}
								disabled={!isNew}
								onchange={() => (source = starter(event, language))}
							>
								<option value="before_save">Before save (can refuse or fill in values)</option>
								<option value="after_save">After save</option>
							</select>
						</div>
						<div class="space-y-1">
							<Label for="hook-language">Language</Label>
							<select
								id="hook-language"
								class="h-9 w-full rounded-md border border-input bg-background px-2 text-sm"
								bind:value={language}
								disabled={!isNew}
								onchange={() => (source = starter(event, language))}
							>
								<option value="rhai">Rhai</option>
								<option value="lua">Lua</option>
							</select>
						</div>
					</div>

					<div class="space-y-1">
						<Label for="hook-source">Script</Label>
						<textarea
							id="hook-source"
							class="min-h-64 w-full rounded-md border border-input bg-background p-3 font-mono text-sm"
							spellcheck="false"
							bind:value={source}></textarea>
					</div>

					<fieldset class="space-y-1">
						<legend class="text-sm font-medium"
							>Also allowed (reading its own model always is)</legend
						>
						{#each approvable.filter((cap) => cap !== 'db::query') as cap (cap)}
							<label class="flex items-center gap-2 text-sm">
								<input
									type="checkbox"
									checked={capabilities.includes(cap)}
									onchange={(e) => toggleCapability(cap, e.currentTarget.checked)}
								/>
								<code>{cap}</code>
							</label>
						{/each}
					</fieldset>

					<fieldset class="space-y-2 rounded-md border border-border p-3">
						<legend class="px-1 text-sm font-medium"
							>Try it on a sample record (nothing is saved)</legend
						>
						<textarea
							aria-label="Sample record (JSON)"
							class="min-h-24 w-full rounded-md border border-input bg-background p-2 font-mono text-sm"
							spellcheck="false"
							bind:value={sample}></textarea>
						<div class="flex flex-wrap items-center gap-3">
							<Input
								aria-label="Roles of the person saving, comma separated"
								placeholder="Roles, comma separated"
								class="max-w-xs"
								bind:value={sampleRoles}
							/>
							<label class="flex items-center gap-2 text-sm">
								<input type="checkbox" bind:checked={sampleNew} /> New record
							</label>
							<Button variant="outline" size="sm" onclick={tryIt} disabled={busy}>Try it</Button>
						</div>
						{#if tried}
							<p role="status" class="text-sm {tried.outcome === 'ok' ? '' : 'text-destructive'}">
								{tried.outcome === 'ok'
									? `Saved as is${tried.result ? `, setting ${JSON.stringify(tried.result)}` : ''}`
									: tried.outcome === 'refused'
										? `Refused: ${tried.message}`
										: `Error: ${tried.message}`}
								({tried.ms} ms)
							</p>
						{/if}
					</fieldset>

					{#if !isNew}
						<div class="space-y-1">
							<Label for="hook-reason">Reason (kept with the version)</Label>
							<Input id="hook-reason" bind:value={reason} maxlength={500} />
						</div>
					{/if}

					<div class="flex flex-wrap gap-2">
						<Button onclick={save} disabled={busy || !label.trim() || !model}>Save</Button>
						{#if selected}
							{#if selected.enabled}
								<Button variant="outline" onclick={() => toggle(false)} disabled={busy}
									>Disable</Button
								>
							{:else}
								<Button variant="outline" onclick={() => toggle(true)} disabled={busy}
									>Enable</Button
								>
							{/if}
						{/if}
					</div>

					{#if selected}
						<section aria-label="Runs" class="space-y-2">
							<h2 class="text-sm font-medium">Last runs</h2>
							{#if runs.length === 0}
								<p class="text-sm text-muted-foreground">It has not run yet.</p>
							{:else}
								<table class="w-full text-sm">
									<thead class="text-left text-xs text-muted-foreground">
										<tr><th>When</th><th>Outcome</th><th>Record</th><th>Message</th><th>ms</th></tr>
									</thead>
									<tbody>
										{#each runs as run, index (index)}
											<tr class="border-t border-border align-top">
												<td class="pr-2 whitespace-nowrap">{new Date(run.date).toLocaleString()}</td
												>
												<td class="pr-2 {run.outcome === 'error' ? 'text-destructive' : ''}"
													>{run.outcome}</td
												>
												<td class="pr-2">{run.record ?? '—'}</td>
												<td class="pr-2">{run.message ?? ''}</td>
												<td>{run.ms}</td>
											</tr>
										{/each}
									</tbody>
								</table>
							{/if}
							<h2 class="pt-2 text-sm font-medium">History</h2>
							<ul class="text-sm text-muted-foreground">
								{#each versions as version, index (index)}
									<li>
										{new Date(version.date).toLocaleString()}: {version.action}, version {version.version},
										{version.author}{version.reason ? ` (${version.reason})` : ''}
									</li>
								{/each}
							</ul>
						</section>
					{/if}
				</section>
			{/if}
		</div>
	{/if}
</div>
