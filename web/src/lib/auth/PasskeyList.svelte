<script lang="ts">
	import { onMount } from 'svelte';
	import { apiFetch } from '$lib/api/client';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { errorMessage, post } from '$lib/auth/mfa';
	import { addPasskey, PASSKEY_CANCELLED, passkeysSupported } from '$lib/auth/passkey';

	let { onchange, oncount }: { onchange: () => void; oncount: (count: number) => void } = $props();

	type Passkey = { id: string; label: string; created_at: number; last_used_at: number | null };

	let passkeys = $state<Passkey[]>([]);
	let label = $state('');
	let recovery = $state<string[] | null>(null);
	let failed = $state('');
	let working = $state(false);

	const day = (unix: number) => new Date(unix * 1000).toLocaleDateString();

	async function load() {
		const response = await apiFetch('/api/auth/mfa/passkeys').catch(() => null);
		if (!response?.ok) return;
		passkeys = (await response.json()).passkeys;
		oncount(passkeys.length);
	}
	onMount(load);

	async function run(send: () => Promise<Awaited<ReturnType<typeof post>> | null>) {
		if (working) return;
		working = true;
		failed = '';
		const answer = await send().catch(() => undefined);
		working = false;
		if (answer === null) failed = PASSKEY_CANCELLED;
		else if (answer === undefined) failed = 'The server could not be reached. Try again.';
		else if (!answer.ok) failed = errorMessage(answer.body, 'That did not work.');
		else {
			label = '';
			recovery = answer.body.recovery_codes ?? recovery;
			await load();
			onchange();
		}
	}

	const add = (event: Event) => {
		event.preventDefault();
		void run(() => addPasskey(label.trim()));
	};
	const remove = (id: string) => run(() => post('/api/auth/mfa/passkeys/remove', { id }));
</script>

<div class="space-y-2 border-t border-border pt-3">
	<p class="text-sm font-medium">Passkeys</p>
	<p class="text-xs text-muted-foreground">
		Sign in with your fingerprint, face or security key instead of typing a code.
	</p>
	{#if recovery}
		<p class="text-xs">
			Keep these recovery codes somewhere safe. They are shown once; each works one time.
		</p>
		<ul class="grid grid-cols-2 gap-x-4 font-mono text-xs">
			{#each recovery as code (code)}<li>{code}</li>{/each}
		</ul>
		<Button variant="outline" onclick={() => (recovery = null)}>I have saved them</Button>
	{/if}
	<ul class="space-y-1">
		{#each passkeys as passkey (passkey.id)}
			<li class="flex items-center justify-between gap-2 text-sm">
				<span>
					{passkey.label}
					<span class="block text-xs text-muted-foreground">
						Added {day(passkey.created_at)}{passkey.last_used_at
							? `, last used ${day(passkey.last_used_at)}`
							: ''}
					</span>
				</span>
				<Button
					variant="ghost"
					onclick={() => remove(passkey.id)}
					disabled={working}
					aria-label={`Remove ${passkey.label}`}
				>
					Remove
				</Button>
			</li>
		{/each}
	</ul>
	{#if passkeysSupported()}
		<form class="flex gap-2" onsubmit={add}>
			<Input
				bind:value={label}
				aria-label="Name for the new passkey"
				placeholder="Name, such as Work laptop"
				maxlength={80}
			/>
			<Button type="submit" variant="outline" disabled={working}>Add a passkey</Button>
		</form>
	{:else}
		<p class="text-xs text-muted-foreground">This browser cannot make passkeys.</p>
	{/if}
	{#if failed}<p role="alert" class="text-sm text-destructive">{failed}</p>{/if}
</div>
