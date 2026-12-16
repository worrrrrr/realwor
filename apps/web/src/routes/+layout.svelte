<script lang="ts">
	import Rails from '#lib/components/layout/Rails.svelte';
	import SidebarLeft from '#lib/components/layout/SidebarLeft.svelte';
	import SidebarRight from '#lib/components/layout/SidebarRight.svelte';
	import Toaster from '#lib/components/ui/Toaster.svelte';
	import { getSettings } from '#lib/remote/settings.remote.ts';
	import { applyThemeToDom } from '#lib/theme.ts';
	import './layout.css';

	let { children } = $props();

	const settings = $derived(await getSettings());

	$effect(() => {
		applyThemeToDom(settings.theme);
	});
</script>

<svelte:head>
	<title>Realwor — AI Agent</title>
</svelte:head>

<div class="flex h-dvh overflow-hidden bg-bg text-fg">
	<Rails />
	<SidebarLeft />
	<main class="min-w-0 flex-1 overflow-hidden">
		{@render children()}
	</main>
	<SidebarRight />
	<Toaster />
</div>
