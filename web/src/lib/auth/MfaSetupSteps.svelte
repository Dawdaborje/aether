<script lang="ts">
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';

	/** Setting up a second factor: the key to add and its first code, then the recovery codes (shown once). */
	let {
		setup,
		recovery,
		code = $bindable(''),
		working,
		confirmLabel,
		errorId,
		onconfirm,
		onsaved
	}: {
		setup: { secret: string; uri: string } | null;
		recovery: string[] | null;
		code?: string;
		working: boolean;
		confirmLabel: string;
		/** The id of the message saying why the last code was refused. */
		errorId?: string;
		onconfirm: () => void;
		onsaved: () => void;
	} = $props();

	const focus = (node: HTMLElement) => node.focus();

	function submit(event: Event) {
		event.preventDefault();
		if (!working && code) onconfirm();
	}
</script>

{#if recovery}
	<p class="text-xs text-muted-foreground">
		Keep these recovery codes somewhere safe. They are shown once, and each works one time if you
		lose your authenticator app.
	</p>
	<pre class="rounded bg-muted p-2 text-sm">{recovery.join('\n')}</pre>
	<Button variant="outline" onclick={onsaved}>I have saved them</Button>
{:else if setup}
	<p class="text-xs text-muted-foreground">
		Add this key to your authenticator app (choose “enter a setup key”, time-based), then type the
		six digits it shows.
	</p>
	<code class="block rounded bg-muted p-2 text-sm break-all">{setup.secret}</code>
	<a class="text-xs underline" href={setup.uri}>Open in an authenticator app on this device</a>
	<form class="space-y-3" onsubmit={submit}>
		<Input
			bind:value={code}
			aria-label="Six-digit code from your authenticator app"
			aria-invalid={errorId ? true : undefined}
			aria-describedby={errorId}
			inputmode="numeric"
			autocomplete="one-time-code"
			placeholder="123456"
			{@attach focus}
		/>
		<Button type="submit" disabled={working || !code}>{confirmLabel}</Button>
	</form>
{/if}
