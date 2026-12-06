<script lang="ts">
	import type { Pathname } from '$app/types';
	import RoleDetail from '$lib/components/org/RoleDetail.svelte';

	let { params }: { params: { db: string; role: string } } = $props();

	const roleName = $derived(decodeURIComponent(params.role));
	const listHref = $derived(`/system-administration/organizations/${params.db}/roles` as Pathname);
</script>

<div class="px-1 py-2 md:px-0">
	<RoleDetail db={params.db} {roleName} {listHref} />
</div>
