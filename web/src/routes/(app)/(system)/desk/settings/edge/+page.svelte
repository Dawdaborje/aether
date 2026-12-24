<script lang="ts">
	import { createMutation, createQuery, useQueryClient } from '@tanstack/svelte-query';
	import { confirmAction } from '$lib/components/dialogs/confirm.svelte';
	import { Button } from '$lib/components/ui/button';
	import { DetailSkeleton } from '$lib/components/ui/skeleton';
	import { errorMessage } from '$lib/errors/report';
	import { orgStore } from '$lib/org/orgStore.svelte';
	import { fetchEdge, makeEdgeSecret, switchEdge, type EdgePlugin } from '$lib/settings/edge';

	/** Settings → Edge: the secret Aether Edge proves itself with, and what plugins do there (docs/architecture/edge.md). */

	const client = useQueryClient();
	const key = $derived(['edge', orgStore.current]);
	const query = createQuery(() => ({ queryKey: key, queryFn: fetchEdge, retry: false }));
	const refresh = () => client.invalidateQueries({ queryKey: key });
	const make = createMutation(() => ({ mutationFn: makeEdgeSecret, onSuccess: refresh }));
	const turn = createMutation(() => ({ mutationFn: switchEdge, onSuccess: refresh }));

	let copied = $state(false);
	const secret = $derived(query.data?.secret);
	const failure = $derived(query.error ?? make.error ?? turn.error);
	const when = (time: string | null) => (time ? new Date(time).toLocaleString() : 'never');

	async function makeSecret() {
		if (
			secret?.has_secret &&
			!(await confirmAction({
				title: 'Make a new secret?',
				description:
					'The edge keeps working with the old one for 24 hours. Put the new one in its settings before then.',
				confirmLabel: 'Make a new secret'
			}))
		)
			return;
		copied = false;
		make.mutate();
	}

	async function turnOff() {
		if (
			await confirmAction({
				title: 'Switch the edge off?',
				description:
					'Aether stops answering it at once: no new logins at your devices, and no figures from them.',
				confirmLabel: 'Switch off'
			})
		)
			turn.mutate(false);
	}

	const does = (p: EdgePlugin) =>
		[
			p.login && 'answers logins',
			p.devices && 'has devices',
			p.script &&
				`runs a script on devices${p.ports.length ? ` (${p.ports.join(', ').replaceAll('tcp:', 'port ')})` : ''}`
		]
			.filter(Boolean)
			.join(', ');
</script>

<svelte:head><title>Edge</title></svelte:head>

<section class="space-y-6">
	<header class="space-y-1">
		<h2 class="text-lg font-semibold tracking-tight">Edge</h2>
		<p class="text-sm text-muted-foreground">
			Aether Edge is the program near your devices. It answers their logins, reads them and changes
			them, for the plugins below.
		</p>
	</header>

	{#if failure}
		<p role="alert" class="text-sm text-destructive">
			{errorMessage(failure, 'That did not work.')}
		</p>
	{/if}

	{#if query.isPending}
		<DetailSkeleton fields={3} label="Loading the edge settings…" />
	{:else if query.data && secret}
		<section
			class="space-y-3 rounded-md border border-border bg-card p-4"
			aria-labelledby="edge-secret"
		>
			<h3 id="edge-secret" class="text-sm font-semibold">Connection</h3>
			{#if make.data}
				<div class="space-y-2 rounded-sm bg-field p-3 text-sm" role="status">
					<p class="font-medium">
						Put this secret in the settings of the edge. It is shown only now.
					</p>
					<p class="font-mono break-all">{make.data.secret}</p>
					<Button
						size="sm"
						variant="outline"
						onclick={() =>
							navigator.clipboard.writeText(make.data!.secret).then(
								() => (copied = true),
								() => {}
							)}>{copied ? 'Copied' : 'Copy'}</Button
					>
				</div>
			{/if}
			{#if secret.has_secret}
				<dl class="grid gap-x-6 gap-y-1 text-sm sm:grid-cols-[max-content_1fr]">
					<dt class="text-muted-foreground">State</dt>
					<dd>{secret.enabled ? 'On' : 'Switched off'}</dd>
					<dt class="text-muted-foreground">Last seen</dt>
					<dd>{when(secret.last_received_at)}</dd>
					{#if secret.last_rejected_at}
						<dt class="text-muted-foreground">Last refused</dt>
						<dd>{when(secret.last_rejected_at)}: {secret.last_rejected_reason}</dd>
					{/if}
				</dl>
			{:else}
				<p class="text-sm text-muted-foreground">
					No edge can connect until you make a secret for it.
				</p>
			{/if}
			<div class="flex flex-wrap gap-2">
				<Button
					size="sm"
					variant={secret.has_secret ? 'outline' : 'default'}
					disabled={make.isPending}
					onclick={makeSecret}
				>
					{secret.has_secret ? 'Make a new secret' : 'Make the secret'}
				</Button>
				{#if secret.has_secret}
					<Button
						size="sm"
						variant="outline"
						disabled={turn.isPending}
						onclick={() => (secret.enabled ? turnOff() : turn.mutate(true))}
					>
						{secret.enabled ? 'Switch off' : 'Switch on'}
					</Button>
				{/if}
			</div>
		</section>

		<section class="space-y-2" aria-labelledby="edge-plugins">
			<h3 id="edge-plugins" class="text-sm font-semibold">Plugins that use it</h3>
			<ul class="divide-y divide-border rounded-md border border-border bg-card">
				{#each query.data.plugins as plugin (plugin.plugin)}
					<li class="px-4 py-3 text-sm">
						<p class="font-medium">
							{plugin.label} <span class="text-muted-foreground">{plugin.version}</span>
						</p>
						<p class="text-muted-foreground">{does(plugin)}</p>
						{#if plugin.script && !plugin.signed}
							<p>Its script is not signed, so the edge will not run it.</p>
						{/if}
					</li>
				{:else}
					<li class="px-4 py-3 text-sm text-muted-foreground">
						No installed plugin uses the edge.
					</li>
				{/each}
			</ul>
		</section>
	{/if}
</section>
