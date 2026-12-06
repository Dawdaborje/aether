<script lang="ts">
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { companyStore } from '$lib/company/companyStore.svelte';
</script>

<!-- The working company, when the organization has the company plugin. -->
{#if companyStore.available && companyStore.currentName}
	<button
		type="button"
		disabled={!companyStore.canSwitch}
		onclick={() => companyStore.openSwitcher()}
		aria-label="Switch company"
		title={companyStore.canSwitch ? 'Switch company' : 'Working company'}
		class="flex h-8 max-w-44 items-center gap-1.5 rounded-md px-2.5 text-sm text-region-muted-foreground transition outline-none enabled:cursor-pointer enabled:hover:bg-region-hover enabled:hover:text-region-hover-foreground disabled:cursor-default"
	>
		<span class="truncate">{companyStore.currentName}</span>
		{#if companyStore.canSwitch}<AppIcon name="chevron-down" class="size-3 shrink-0 opacity-60" />{/if}
	</button>
{/if}
