<script setup lang="ts">
/**
 * 指挥舱紧凑快捷传送胶囊组
 */
import UiButton from '@/components/ui/UiButton.vue'
import Icon from '@/components/ui/Icon.vue'
import { useI18n } from 'vue-i18n'

defineProps<{
  vamRoot: string | null
  screenshotPath: string | null
  appearancePresetPath: string | null
  clothingPresetPath: string | null
}>()

defineEmits<{
  open: [path: string]
  gameConfig: []
}>()

useI18n()
</script>

<template>
  <div class="quick-actions">
    <UiButton size="sm" :disabled="!vamRoot" @click="vamRoot && $emit('open', vamRoot)">
      <Icon name="folder" :size="14" />
      {{ $t('dashboard.gameRoot') }}
    </UiButton>
    <UiButton
      size="sm"
      :disabled="!screenshotPath"
      @click="screenshotPath && $emit('open', screenshotPath)"
    >
      <Icon name="image" :size="14" />
      {{ $t('dashboard.screenshotDirectory') }}
    </UiButton>
    <UiButton
      size="sm"
      :disabled="!appearancePresetPath"
      @click="appearancePresetPath && $emit('open', appearancePresetPath)"
    >
      <Icon name="user" :size="14" />
      {{ $t('dashboard.appearancePresetDirectory') }}
    </UiButton>
    <UiButton
      size="sm"
      :disabled="!clothingPresetPath"
      @click="clothingPresetPath && $emit('open', clothingPresetPath)"
    >
      <Icon name="package" :size="14" />
      {{ $t('dashboard.clothingPresetDirectory') }}
    </UiButton>
    <UiButton v-if="vamRoot" size="sm" @click="$emit('gameConfig')">
      <Icon name="settings" :size="14" />
      {{ $t('dashboard.gameConfig') }}
    </UiButton>
  </div>
</template>

<style scoped>
.quick-actions {
  display: flex;
  flex-wrap: wrap;
  gap: var(--space-2);
}
</style>
