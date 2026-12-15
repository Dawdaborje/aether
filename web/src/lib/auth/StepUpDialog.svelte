<script lang="ts">
	import { resolve } from '$app/paths';
	import * as AlertDialog from '$lib/components/ui/alert-dialog';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { errorMessage, post } from '$lib/auth/mfa';
	import { PASSKEY_CANCELLED, passkeysSupported, usePasskey } from '$lib/auth/passkey';
	import { apiFetch } from '$lib/api/client';
	import { stepUpState } from './stepUp.svelte';

	let open = $derived(stepUpState.pending !== null);
	let code = $state('');
	let recoveryMode = $state(false);
	let failed = $state('');
	let working = $state(false);

	// Closing the dialog any way but a right code counts as "no".
	$effect(() => {
		if (!open && stepUpState.pending) stepUpState.answer(false);
		if (!open) {
			code = '';
			failed = '';
			recoveryMode = false;
		}
	});

	const focus = (node: HTMLElement) => node.focus();

	let hasPasskey = $state(false);
	$effect(() => {
		hasPasskey = false;
		if (stepUpState.pending !== 'step_up' || !passkeysSupported()) return;
		void apiFetch('/api/auth/mfa/passkeys')
			.then(async (response) => response.ok && (await response.json()).passkeys.length > 0)
			.then((found) => (hasPasskey = found))
			.catch(() => {});
	});

	async function passkey() {
		if (working) return;
		working = true;
		failed = '';
		const answer = await usePasskey(
			'/api/auth/mfa/passkeys/assert-options',
			'/api/auth/mfa/passkeys/step-up'
		).catch(() => undefined);
		working = false;
		if (answer === null) failed = PASSKEY_CANCELLED;
		else if (answer?.ok) stepUpState.answer(true);
		else failed = errorMessage(answer?.body, 'The server could not be reached. Try again.');
	}

	async function submit(event: Event) {
		event.preventDefault();
		if (working || !code.trim()) return;
		working = true;
		failed = '';
		const answer = await post('/api/auth/mfa/step-up', { code: code.trim() }).catch(() => null);
		working = false;
		if (!answer) failed = 'The server could not be reached. Try again.';
		else if (answer.ok) stepUpState.answer(true);
		else failed = errorMessage(answer.body, 'That did not work.');
	}
</script>

<AlertDialog.Root bind:open>
	<AlertDialog.Content>
		<AlertDialog.Header>
			<AlertDialog.Title>Confirm it is you</AlertDialog.Title>
			<AlertDialog.Description>
				{#if stepUpState.pending === 'enroll'}
					Set up a second factor first, then try again.
				{:else if recoveryMode}
					Enter one of your recovery codes.
				{:else}
					Enter the six-digit code from your authenticator app.
				{/if}
			</AlertDialog.Description>
		</AlertDialog.Header>
		{#if stepUpState.pending === 'enroll'}
			<AlertDialog.Footer>
				<AlertDialog.Cancel>Cancel</AlertDialog.Cancel>
				<Button href={resolve('/profile')} onclick={() => stepUpState.answer(false)}>
					Open my profile
				</Button>
			</AlertDialog.Footer>
		{:else}
			<form class="space-y-3" onsubmit={submit}>
				{#if hasPasskey}
					<Button type="button" class="w-full" onclick={passkey} disabled={working}>
						Use your passkey
					</Button>
				{/if}
				{#key recoveryMode}
					<Input
						bind:value={code}
						aria-label={recoveryMode ? 'Recovery code' : 'Six-digit code'}
						aria-invalid={failed ? true : undefined}
						aria-describedby="step-up-error"
						inputmode={recoveryMode ? 'text' : 'numeric'}
						autocomplete={recoveryMode ? 'off' : 'one-time-code'}
						spellcheck={false}
						{@attach focus}
					/>
				{/key}
				<p id="step-up-error" class="text-sm text-destructive" role="alert">{failed}</p>
				<button
					type="button"
					class="text-sm underline"
					onclick={() => {
						recoveryMode = !recoveryMode;
						code = '';
					}}
				>
					{recoveryMode ? 'Use a code from the app' : 'Use a recovery code'}
				</button>
				<AlertDialog.Footer>
					<AlertDialog.Cancel disabled={working}>Cancel</AlertDialog.Cancel>
					<Button type="submit" disabled={working || !code.trim()}>Confirm</Button>
				</AlertDialog.Footer>
			</form>
		{/if}
	</AlertDialog.Content>
</AlertDialog.Root>
