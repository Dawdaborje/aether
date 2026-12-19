<script lang="ts">
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { navHref } from '$lib/components/layout/nav';
	import { notificationsStore } from '$lib/notifications/notificationsStore.svelte';
	import { m } from '$lib/paraglide/messages';
	import { approvalsStore, onApprovals } from './approvalsStore.svelte';

	// Read again when the live stream comes back: changes made meanwhile are not replayed.
	$effect(() => {
		void notificationsStore.connected;
		void approvalsStore.load();
	});
	$effect(() => onApprovals(() => void approvalsStore.load()));

	const label = $derived(
		approvalsStore.count > 0
			? m.approvals_button_count({ count: approvalsStore.count })
			: m.approvals_button()
	);
</script>

<!-- eslint-disable svelte/no-navigation-without-resolve -- navHref() applies the base path -->
<a
	href={navHref('/approvals')}
	aria-label={label}
	title={label}
	class="relative flex size-8 items-center justify-center rounded-md text-region-muted-foreground transition outline-none hover:bg-region-hover hover:text-region-hover-foreground focus-visible:ring-2 focus-visible:ring-region-ring"
>
	<AppIcon name="user-check" class="size-[18px]" />
	{#if approvalsStore.count > 0}
		<span
			data-testid="approvals-count"
			class="absolute -top-0.5 -right-0.5 flex min-w-4 items-center justify-center rounded-full bg-highlight px-1 text-xs leading-4 font-semibold text-highlight-foreground ring-2 ring-region"
		>
			{approvalsStore.count > 99 ? '99+' : approvalsStore.count}
		</span>
	{/if}
</a>
<!-- eslint-enable svelte/no-navigation-without-resolve -->
