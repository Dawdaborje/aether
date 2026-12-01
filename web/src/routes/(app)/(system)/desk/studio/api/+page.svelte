<script lang="ts">
	import ControlPanel from '$lib/components/layout/shell/ControlPanel.svelte';
	import { Badge } from '$lib/components/ui/badge';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
	import { Textarea } from '$lib/components/ui/textarea';
	import { TableSkeleton } from '$lib/components/ui/skeleton';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { browser } from '$app/environment';
	import { onMount } from 'svelte';
	import { createQuery } from '@tanstack/svelte-query';
	import { authSession } from '$lib/auth/session.svelte';
	import { landingPath } from '$lib/auth/landing';
	import { orgStore } from '$lib/org/orgStore.svelte';
	import {
		fetchOrganizationPlugins,
		fetchPluginFunctions,
		type PluginFunction
	} from '$lib/apps/catalogApi';
	import { callFunction, type CallOutcome } from '$lib/studio/api';

	onMount(() => {
		if (!authSession.isDeveloper) {
			void goto(resolve(landingPath(authSession.me?.user)));
			return;
		}
		void orgStore.load();
	});

	const org = $derived(orgStore.current);
	const installed = createQuery(() => ({
		queryKey: ['studio', 'api', 'installed', org],
		queryFn: () => fetchOrganizationPlugins(org!),
		enabled: browser && authSession.isDeveloper && !!org
	}));
	const plugins = $derived(
		(installed.data?.installed ?? [])
			.filter((plugin) => plugin.is_enabled)
			.sort((a, b) => a.name.localeCompare(b.name))
	);

	let pluginName = $state('');
	$effect(() => {
		if (!pluginName && plugins.length) pluginName = plugins[0].name;
	});
	const version = $derived(plugins.find((plugin) => plugin.name === pluginName)?.version);

	const functions = createQuery(() => ({
		queryKey: ['studio', 'api', 'functions', pluginName, version],
		queryFn: () => fetchPluginFunctions(pluginName, version!),
		enabled: browser && !!pluginName && !!version
	}));

	let query = $state('');
	let selected = $state<PluginFunction | null>(null);
	let payload = $state('{}');
	let sending = $state(false);
	let outcome = $state<CallOutcome | null>(null);
	let payloadError = $state<string | null>(null);

	const listed = $derived(
		(functions.data?.functions ?? []).filter(
			(fn) => fn.exported && fn.name.toLowerCase().includes(query.trim().toLowerCase())
		)
	);

	// A new plugin starts over.
	$effect(() => {
		void pluginName;
		selected = null;
		outcome = null;
	});

	function pick(fn: PluginFunction) {
		selected = fn;
		outcome = null;
		payloadError = null;
		// A command says what it takes: start from those names.
		const args = fn.commands.flatMap((command) => command.args ?? []);
		payload = args.length
			? JSON.stringify(Object.fromEntries(args.map((arg) => [arg.name, null])), null, 2)
			: '{}';
	}

	async function send() {
		if (!selected || sending) return;
		let body: unknown;
		try {
			body = payload.trim() ? JSON.parse(payload) : {};
		} catch (error) {
			payloadError = `The payload is not JSON: ${(error as Error).message}`;
			return;
		}
		payloadError = null;
		sending = true;
		try {
			outcome = await callFunction(pluginName, selected.name, body);
		} catch {
			outcome = { status: 0, ms: 0, body: 'The server could not be reached.' };
		} finally {
			sending = false;
		}
	}

	const pretty = (value: unknown) =>
		typeof value === 'string' ? value : JSON.stringify(value, null, 2);
</script>

{#if authSession.isDeveloper}
	<ControlPanel
		crumbs={[{ label: 'Developer tools', href: '/desk/studio' }, { label: 'API explorer' }]}
	/>
	<div class="w-full max-w-6xl space-y-6 px-4 py-6 md:px-6">
		<header class="space-y-1">
			<h1 class="text-2xl font-normal tracking-tight md:text-3xl">API explorer</h1>
			<p class="text-sm text-muted-foreground">
				Calls go to <code class="font-mono text-xs"
					>POST /api/plugins/&lt;plugin&gt;/&lt;function&gt;</code
				>
				as you, with your roles and the plugin’s rules, against this organization’s live data.
			</p>
		</header>

		{#if !org}
			<p class="text-sm text-muted-foreground">Opening the organization…</p>
		{:else if installed.isPending}
			<TableSkeleton />
		{:else if installed.error}
			<p class="text-sm text-destructive" role="alert">{installed.error.message}</p>
		{:else if plugins.length === 0}
			<p class="text-sm text-muted-foreground">No plugin is installed and enabled here.</p>
		{:else}
			<div class="grid gap-6 lg:grid-cols-[18rem_minmax(0,1fr)]">
				<!-- Functions of the chosen plugin -->
				<aside class="space-y-3" aria-label="Functions">
					<NativeSelect
						aria-label="Plugin"
						class="w-full"
						value={pluginName}
						onchange={(event) => (pluginName = event.currentTarget.value)}
					>
						{#each plugins as plugin (plugin.name)}
							<NativeSelectOption value={plugin.name}
								>{plugin.name} · {plugin.version}</NativeSelectOption
							>
						{/each}
					</NativeSelect>
					<Input
						type="search"
						placeholder="Filter functions"
						aria-label="Filter functions"
						bind:value={query}
					/>
					{#if functions.isPending}
						<TableSkeleton />
					{:else if functions.error}
						<p class="text-sm text-destructive" role="alert">{functions.error.message}</p>
					{:else}
						{#if functions.data && !functions.data.inspected}
							<p class="text-xs text-muted-foreground">
								The plugin’s code could not be read: only the functions its manifest names show.
							</p>
						{/if}
						<ul class="max-h-[60vh] divide-y divide-border overflow-y-auto bg-card">
							{#each listed as fn (fn.name)}
								<li>
									<button
										type="button"
										class="flex w-full flex-col items-start gap-1 border-l-2 px-3 py-2 text-left hover:bg-layer-hover {selected?.name ===
										fn.name
											? 'border-primary bg-muted'
											: 'border-transparent'}"
										aria-current={selected?.name === fn.name ? 'true' : undefined}
										onclick={() => pick(fn)}
									>
										<span class="font-mono text-sm">{fn.name}</span>
										<span class="flex flex-wrap gap-1">
											{#if fn.public}<Badge variant="outline">public</Badge>{/if}
											{#if fn.commands.length}<Badge variant="outline">command</Badge>{/if}
											{#if fn.schedules.length}<Badge variant="outline">schedule</Badge>{/if}
											{#if fn.listens_to.length}<Badge variant="outline">event</Badge>{/if}
										</span>
									</button>
								</li>
							{:else}
								<li class="px-3 py-2 text-sm text-muted-foreground">No function matches.</li>
							{/each}
						</ul>
					{/if}
				</aside>

				<!-- Request and answer -->
				<section class="min-w-0 space-y-4" aria-label="Request">
					{#if !selected}
						<p class="bg-card p-6 text-sm text-muted-foreground">Pick a function to call it.</p>
					{:else}
						<div class="space-y-1">
							<h2 class="font-mono text-base">{pluginName}.{selected.name}</h2>
							{#each selected.commands as command (command.name)}
								{#if command.help}<p class="text-sm text-muted-foreground">{command.help}</p>{/if}
							{/each}
							{#if selected.listens_to.length}
								<p class="text-xs text-muted-foreground">
									Runs on {selected.listens_to.join(', ')}.
								</p>
							{/if}
						</div>
						<label class="block space-y-1.5">
							<span class="text-sm">Payload (JSON)</span>
							<Textarea
								class="min-h-40 font-mono text-xs"
								spellcheck={false}
								bind:value={payload}
								onkeydown={(event) => {
									if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
										event.preventDefault();
										void send();
									}
								}}
							/>
						</label>
						{#if payloadError}<p class="text-sm text-destructive" role="alert">
								{payloadError}
							</p>{/if}
						<div class="flex items-center gap-3">
							<Button onclick={send} disabled={sending}>{sending ? 'Calling…' : 'Call'}</Button>
							<span class="text-xs text-muted-foreground">Ctrl+Enter</span>
						</div>

						{#if outcome}
							<div class="space-y-2" aria-live="polite">
								<div class="flex items-center gap-3 text-sm">
									<Badge
										variant={outcome.status >= 200 && outcome.status < 300
											? 'secondary'
											: 'destructive'}>{outcome.status || 'No answer'}</Badge
									>
									<span class="text-muted-foreground">{outcome.ms} ms</span>
								</div>
								<pre
									class="max-h-[50vh] overflow-auto bg-card p-4 font-mono text-xs whitespace-pre-wrap">{pretty(
										outcome.body
									)}</pre>
							</div>
						{/if}
					{/if}
				</section>
			</div>
		{/if}
	</div>
{/if}
