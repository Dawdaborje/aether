<script lang="ts">
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { Button } from '$lib/components/ui/button';

	let {
		/** Full-page takeover vs sticky strip while the shell is already up. */
		variant = 'page',
		/** Auto-reconnect loop is running. */
		retrying = true,
		/** How many failed bootstrap attempts so far (optional). */
		attempt = 0,
		/** Manual retry; defaults to a full reload. */
		onRetry
	}: {
		variant?: 'page' | 'banner';
		retrying?: boolean;
		attempt?: number;
		onRetry?: () => void;
	} = $props();

	function retry() {
		if (onRetry) onRetry();
		else window.location.reload();
	}
</script>

{#snippet pulse()}
	<span class="relative flex size-2 shrink-0" aria-hidden="true">
		{#if retrying}
			<span class="absolute inline-flex size-full animate-ping rounded-full bg-warning/60"></span>
		{/if}
		<span
			class="relative inline-flex size-2 rounded-full {retrying
				? 'bg-warning'
				: 'bg-muted-foreground'}"
		></span>
	</span>
{/snippet}

{#if variant === 'banner'}
	<div
		class="sticky top-0 z-50 border-b border-border bg-card/95 text-card-foreground backdrop-blur"
		role="alert"
		aria-live="polite"
	>
		<div class="mx-auto flex h-11 max-w-5xl items-center justify-center gap-3 px-4 text-sm">
			{@render pulse()}
			<span class="min-w-0 truncate">
				<span class="font-medium">Connection lost.</span>
				<span class="text-muted-foreground">
					{retrying ? 'Reconnecting…' : 'Waiting for the server.'}
				</span>
			</span>
			<Button size="sm" variant="ghost" class="shrink-0" onclick={retry}>Retry now</Button>
		</div>
	</div>
{:else}
	<div
		class="flex min-h-screen w-full items-center justify-center bg-background px-6 py-12"
		role="alert"
		aria-live="polite"
		aria-busy={retrying}
	>
		<div class="flex w-full max-w-sm flex-col items-center text-center">
			<div
				class="flex size-16 items-center justify-center rounded-full bg-muted text-muted-foreground ring-8 ring-muted/40"
				aria-hidden="true"
			>
				<AppIcon name="cloud-off" class="size-7" />
			</div>

			<h1 class="mt-8 text-2xl font-semibold tracking-tight">We'll be right back</h1>
			<p class="mt-3 text-sm leading-relaxed text-muted-foreground">
				We can't reach the server at the moment.
				{retrying
					? 'You don’t need to do anything: this page reconnects on its own as soon as it’s back.'
					: 'Try again in a moment.'}
			</p>

			<div
				class="mt-8 inline-flex items-center gap-2.5 rounded-full border border-border bg-card px-4 py-1.5 text-xs text-muted-foreground"
			>
				{@render pulse()}
				{#if retrying}
					Reconnecting{#if attempt > 0}<span class="tabular-nums">&nbsp;· attempt {attempt}</span
						>{/if}
				{:else}
					Not connected
				{/if}
			</div>

			<Button class="mt-8" onclick={retry}>
				<AppIcon name="refresh" class="size-4" data-icon="inline-start" />
				Try again
			</Button>

			<p class="mt-10 text-xs text-muted-foreground">
				If this keeps happening, contact your administrator.
			</p>
		</div>
	</div>
{/if}
