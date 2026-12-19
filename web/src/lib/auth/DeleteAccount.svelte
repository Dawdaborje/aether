<script lang="ts">
	import { resolve } from '$app/paths';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { Label } from '$lib/components/ui/label';
	import { announceSessionChanged } from './session.svelte';
	import { deleteAccount } from './signUp';

	let open = $state(false);
	let password = $state('');
	let working = $state(false);
	let error = $state('');

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		if (working) return;
		working = true;
		error = '';
		try {
			await deleteAccount(password);
			announceSessionChanged(true);
			// A full load: nothing of the old session stays in memory.
			location.assign(resolve('/login'));
		} catch (err) {
			error = err instanceof Error ? err.message : 'Your account could not be deleted.';
			working = false;
		}
	}
</script>

<section class="space-y-3 border-t border-border pt-6" aria-labelledby="delete-account">
	<h2 id="delete-account" class="text-sm font-semibold">Delete my account</h2>
	<p class="max-w-prose text-sm text-muted-foreground">
		Your name, email address, photo, password, devices and memberships are removed. Records you worked
		on stay with the organization, without your name on your account. This cannot be undone.
	</p>
	{#if open}
		<form class="max-w-sm space-y-3" onsubmit={submit}>
			<div class="space-y-1.5">
				<Label for="delete-password">Your password</Label>
				<Input
					id="delete-password"
					type="password"
					bind:value={password}
					autocomplete="current-password"
					aria-describedby="delete-password-help"
				/>
				<p id="delete-password-help" class="text-xs text-muted-foreground">
					Leave this empty if you never had one, for example because you sign in with Google.
				</p>
			</div>
			{#if error}<p class="text-sm text-destructive" role="alert">{error}</p>{/if}
			<div class="flex gap-2">
				<Button type="submit" variant="destructive" disabled={working}>
					{working ? 'Deleting…' : 'Delete my account for good'}
				</Button>
				<Button type="button" variant="ghost" disabled={working} onclick={() => (open = false)}
					>Cancel</Button
				>
			</div>
		</form>
	{:else}
		<Button variant="outline" onclick={() => (open = true)}>Delete my account</Button>
	{/if}
</section>
