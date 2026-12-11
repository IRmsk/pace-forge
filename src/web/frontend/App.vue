<script setup lang="ts">
// 迁移期：已接管的面板挂到 index.html 留出的对应位置，其余面板仍由经典脚本渲染。
import { NDialogProvider } from 'naive-ui';
import AccountPanel from './components/AccountPanel.vue';
import MapView from './components/MapView.vue';
import RecordsPanel from './components/RecordsPanel.vue';
import RunPanel from './components/RunPanel.vue';
import SettingsPanel from './components/SettingsPanel.vue';
</script>

<template>
  <NDialogProvider>
    <Teleport to="#vue-accounts"><AccountPanel /></Teleport>
    <Teleport to="#vue-run"><RunPanel /></Teleport>
    <Teleport to="#vue-map"><MapView /></Teleport>
    <Teleport to="#vue-settings"><SettingsPanel /></Teleport>
    <Teleport to="#vue-records"><RecordsPanel /></Teleport>
  </NDialogProvider>
</template>
