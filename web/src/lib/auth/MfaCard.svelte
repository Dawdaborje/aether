<script lang="ts">
	import { onMount } from 'svelte';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { authSession } from '$lib/auth/session.svelte';
	import MfaSetupSteps from '$lib/auth/MfaSetupSteps.svelte';
	import PasskeyList from '$lib/auth/PasskeyList.svelte';
	import { errorMessage, mfaStatus, post, type MfaStatus } from '$lib/auth/mfa';

	let status = $state<MfaStatus | null>(null);
	let setup = $state<{ secret: string; uri: string } | null>(null);
	let recovery = $state<string[] | null>(null);
	let code = $state('');
	let failed = $state<string | null>(null);
	let working = $state(false);
	let hasPasskey = $state(false);

	async function load() {
		status = await mfaStatus();
	}
	onMount(load);

	async function run(path: string, body: unknown, done: (answer: any) => void) {
		if (working) return;
		working = true;
		failed = null;
		const answer = await post(path, body);
		working = false;
		if (!answer.ok) {
			failed = errorMessage(answer.body, 'That did not work.');
			return;
		}
		code = '';
		done(answer.body);
		await load();
	}

	const start = () =>
		run(
			'/api/auth/mfa/enroll',
			{ account: authSession.me?.user?.username ?? '' },
			(answer) => (setup = answer)
		);
	const confirm = () =>
		run('/api/auth/mfa/confirm', { code }, (answer) => {
			setup = null;
			recovery = answer.recovery_codes;
		});
	const remove = () => run('/api/auth/mfa/remove', { code }, () => (recovery = null));
	const forget = () => run('/api/auth/mfa/forget-devices', {}, () => {});
</script>

{#if status}
	<section class="space-y-3 rounded-lg border border-border p-4">
		<p class="text-sm font-medium">Two-step sign-in</p>
		{#if recovery || setup}
			<MfaSetupSteps
				{setup}
				{recovery}
				bind:code
				{working}
				confirmLabel="Turn on"
				onconfirm={confirm}
				onsaved={() => (recovery = null)}
			/>
		{:else if status.app}
			<p class="text-xs text-muted-foreground">
				On. The app asks for a code when you connect it. {status.recovery_codes_left} recovery codes left.
			</p>
			<!-- Under `required` the server keeps the app unless a passkey is left. -->
			{#if status.policy !== 'required' || hasPasskey}
				<Input
					bind:value={code}
					placeholder="A code or a recovery code"
					autocomplete="one-time-code"
				/>
				<Button variant="outline" onclick={remove} disabled={working || !code}>Turn off</Button>
			{:else}
				<p class="text-xs text-muted-foreground">Your organization requires it.</p>
			{/if}
		{:else}
			<p class="text-xs text-muted-foreground">
				{status.policy === 'required'
					? 'Your organization requires a second step to connect the app.'
					: 'Ask for a code from an authenticator app when you connect the app.'}
			</p>
			<Button onclick={start} disabled={working}>Set up</Button>
		{/if}
		<!-- Outside the branches above: someone with only passkeys can have trusted browsers too. -->
		{#if status.trusted_devices}
			<p class="text-xs text-muted-foreground">
				Browsers not asked for a code: {status.trusted_devices}
			</p>
			<Button variant="outline" onclick={forget} disabled={working}>Forget them</Button>
		{/if}
		{#if failed}<p role="alert" class="text-sm text-destructive">{failed}</p>{/if}
		<PasskeyList onchange={load} oncount={(count) => (hasPasskey = count > 0)} />
	</section>
{/if}
