<script lang="ts">
	import { apiFetch } from '$lib/api/client';
	import { createMutation, createQuery, useQueryClient } from '@tanstack/svelte-query';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import type { PageNode } from '$lib/dsl/types';
	import { text } from '$lib/pages/pageContext.svelte';

	/**
	 * `<login bridge="jmap" title="Your mailbox" help="Your user name and password on the mail server."/>`: where a person
	 * connects their own login for a bridge that works on their behalf (their mailbox). The kernel checks the login with the
	 * service before keeping it, stores the password encrypted, and never shows it again; plugins never see it. Offers
	 * "Disconnect" when a login is kept. After connecting or disconnecting the page moves to `redirect` if there is one.
	 */
	let { node }: { node: PageNode } = $props();

	const bridge = $derived(text(node.bridge) ?? '');
	let username = $state('');
	let secret = $state('');
	let busy = $state(false);
	let error = $state<string | null>(null);
	let done = $state<string | null>(null);

	const url = $derived(`/api/ui/bridge-credentials/${encodeURIComponent(bridge)}`);
	const client = useQueryClient();
	const credentials = createQuery(() => ({
		queryKey: ['bridge-credentials', bridge],
		queryFn: async () => {
			const r = await apiFetch(url);
			if (!r.ok) {
				throw new Error(
					((await r.json().catch(() => ({}))) as { error?: string }).error ??
						'That could not be read.'
				);
			}
			return (await r.json()) as { connected: boolean; username: string | null };
		}
	}));
	const connected = $derived(credentials.data?.connected ?? false);
	const name = $derived(credentials.data?.username ?? '');
	$effect(() => {
		if (credentials.error) error = credentials.error.message;
	});

	const change = createMutation(() => ({
		mutationFn: async (init: RequestInit) => {
			const r = await apiFetch(url, init);
			if (!r.ok) {
				throw new Error(
					((await r.json().catch(() => ({}))) as { error?: string }).error ?? 'That did not work.'
				);
			}
		},
		onSettled: () => client.invalidateQueries({ queryKey: ['bridge-credentials', bridge] })
	}));

	async function save(event: Event) {
		event.preventDefault();
		busy = true;
		error = null;
		done = null;
		try {
			await change.mutateAsync({
				method: 'PUT',
				headers: { 'content-type': 'application/json' },
				body: JSON.stringify({ username, secret })
			});
			done = 'Connected.';
		} catch (err) {
			error = err instanceof Error ? err.message : 'That did not work.';
		} finally {
			busy = false;
			secret = '';
		}
	}

	async function disconnect() {
		busy = true;
		error = null;
		try {
			await change.mutateAsync({ method: 'DELETE' });
		} catch {
			// As before: a failed disconnect still reads the state again.
		}
		busy = false;
		done = 'Disconnected.';
	}
</script>

<section class="flex max-w-md flex-col gap-3" data-part="page.login">
	<h2 class="text-base font-semibold">{text(node.title) ?? 'Your login'}</h2>
	{#if text(node.help)}<p class="text-sm text-muted-foreground">{text(node.help)}</p>{/if}
	{#if connected}
		<p class="text-sm">Connected as <strong>{name}</strong>.</p>
		<div>
			<Button size="sm" variant="outline" disabled={busy} onclick={disconnect}>Disconnect</Button>
		</div>
	{/if}
	<form class="flex flex-col gap-2" onsubmit={save}>
		<label class="text-sm" for="login-user">User name</label>
		<Input id="login-user" autocomplete="username" bind:value={username} required />
		<label class="text-sm" for="login-secret">Password</label>
		<Input
			id="login-secret"
			type="password"
			autocomplete="current-password"
			bind:value={secret}
			required
		/>
		<div>
			<Button size="sm" type="submit" disabled={busy}
				>{connected ? 'Replace login' : 'Connect'}</Button
			>
		</div>
	</form>
	{#if error}<p class="text-xs text-destructive" role="alert">{error}</p>{/if}
	{#if done}<p class="text-xs text-muted-foreground" role="status">{done}</p>{/if}
</section>
