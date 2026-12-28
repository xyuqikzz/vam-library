<script setup lang="ts">
/**
 * 沉浸全画幅资源卡片（Immersive Full-Bleed Gallery Card）
 * 预览图铺满整张圆角卡片，底衬柔光环境层消除竖图黑边，
 * 标题与作者融合在底部清透暗渐变流体铭牌上，角标与悬停动作为烟黑色胶囊。
 */
import { computed } from 'vue'
import { useI18n } from 'vue-i18n'
import Icon from '@/components/ui/Icon.vue'
import UiButton from '@/components/ui/UiButton.vue'
import { formatSize } from '@/utils/bytes'
import { resourceColor, resourceThumbnail, resourceVersion } from '@/utils/resourcePresentation'
import { vMarquee, vTilt } from '@/composables/useMotion'

export interface CardResource {
  id: string
  name: string
  creator?: string
  version?: number
  size_bytes?: number
  resource_types?: string[]
  enabled?: boolean
}

const props = defineProps<{
  item: CardResource
  image?: string | null
  selected?: boolean
  multiSelect?: boolean
  checked?: boolean
  disabled?: boolean
  selectionDisabled?: boolean
  favoriteDisabled?: boolean
  typeLabel?: string
  missing?: number
  favorite?: boolean
  favoriteTitle?: string
  canFavorite?: boolean
  canLaunch?: boolean
  loading?: boolean
  landscape?: boolean
  fresh?: boolean
}>()

const emit = defineEmits<{
  select: []
  details: []
  launch: []
  favorite: []
  toggle: [event: MouseEvent]
  more: [event: MouseEvent]
  imageError: []
}>()

const { t } = useI18n()
const type = computed(() => props.item.resource_types?.[0] || 'other')
</script>

<template>
  <article
    v-tilt="!loading"
    class="package-card motion-hover-lift"
    :class="{
      selected: selected || checked,
      landscape,
      loading,
      'is-disabled': item.enabled === false,
      'large-card': !landscape,
      'small-card': landscape,
    }"
    :style="{ '--thumb': resourceThumbnail(type), '--type-color': resourceColor(type) }"
    @contextmenu.prevent="emit('more', $event)"
  >
    <!-- 沉浸全画幅预览舞台：柔光环境衬底 + 完整不裁切主图 -->
    <div class="package-preview large-card-thumb small-card-thumb" :class="{ 'motion-shimmer': loading }">
      <template v-if="image && !loading">
        <img
          class="preview-backdrop"
          aria-hidden="true"
          data-resource-preview
          :src="image"
          alt=""
          loading="lazy"
        />
        <img
          class="preview-main"
          data-resource-preview
          :src="image"
          :alt="item.name"
          loading="lazy"
          @error="emit('imageError')"
        />
      </template>
      <Icon v-else-if="!loading" name="image" :size="34" class="image-placeholder" />
    </div>

    <!-- 底部清透暗渐变流体铭牌 -->
    <div class="package-info">
      <template v-if="loading">
        <span class="skeleton motion-shimmer" />
        <span class="skeleton short motion-shimmer" />
      </template>
      <template v-else>
        <div class="package-title-clip">
          <strong v-marquee :title="item.name">{{ item.name }}</strong>
        </div>
        <div class="package-meta">
          <slot name="meta">
            <span>
              {{ item.creator }}
              <template v-if="item.version !== undefined">· {{ resourceVersion(item) }}</template>
            </span>
            <span v-if="item.size_bytes !== undefined">{{ formatSize(item.size_bytes) }}</span>
          </slot>
        </div>
      </template>
    </div>

    <button
      type="button"
      class="card-hit-target"
      :aria-label="item.name"
      :aria-pressed="selected || checked"
      :disabled="disabled || loading"
      @click="emit('select')"
      @dblclick="emit('details')"
      @keydown.space.prevent="emit('details')"
      @keydown.enter.prevent="canLaunch ? emit('launch') : emit('select')"
    >
      <span class="sr-only">{{ item.name }}</span>
    </button>

    <span v-if="!loading" class="package-type obsidian-chip">
      <span />
      {{ typeLabel || t('resourceType.' + type) }}
    </span>

    <label v-if="multiSelect" class="package-check cleanup-select" :class="{ checked }" @click.stop>
      <input
        type="checkbox"
        :checked="checked"
        :aria-label="item.id"
        :disabled="disabled || selectionDisabled"
        @click.stop="emit('toggle', $event)"
      />
    </label>
    <div v-else class="package-badges">
      <span v-if="item.enabled === false" class="package-disabled">{{ t('profiles.disabledBadge') }}</span>
      <span v-if="fresh" class="package-new">{{ t('ui.new') }}</span>
      <span v-if="missing" class="package-missing">{{ t('ui.missing', { count: missing }) }}</span>
      <span
        v-if="favorite"
        class="package-favorite"
        :title="favoriteTitle || t('ui.favorite')"
        :aria-label="favoriteTitle || t('ui.favorite')"
      >
        <Icon name="star" :size="14" />
      </span>
    </div>

    <slot name="badge" />

    <!-- 右下角悬浮快捷操作（仅在可启动或可收藏时显示，右键仍可打开更多菜单） -->
    <div v-if="!loading && !multiSelect && (canLaunch || canFavorite)" class="package-hover obsidian-chip">
      <UiButton
        v-if="canLaunch"
        variant="primary"
        icon="play"
        icon-only
        size="sm"
        class="package-play"
        :aria-label="t('gameContent.launchScene')"
        :disabled="disabled"
        @click.stop="emit('launch')"
      />
      <UiButton
        v-if="canFavorite"
        variant="ghost"
        size="sm"
        icon="star"
        icon-only
        class="image-action"
        :aria-label="t('ui.favorite')"
        :disabled="disabled || favoriteDisabled"
        @click.stop="emit('favorite')"
      />
    </div>
  </article>
</template>

<style scoped>
.package-card {
  --material-chip: var(--material-on-image);
  position: relative;
  display: block;
  min-width: 0;
  aspect-ratio: var(--resource-card-ratio);
  overflow: hidden;
  border-radius: var(--radius-card);
  background: var(--bg-elevated);
  box-shadow: var(--hairline-panel);
  transition: box-shadow var(--duration-fast) var(--ease);
}

.package-card:not(.selected):not(.loading):hover {
  box-shadow: var(--hairline-control);
}

.package-card.selected {
  box-shadow: var(--ring-selected);
}

.package-card:has(.card-hit-target:focus-visible) {
  box-shadow: var(--focus-ring);
}

.package-preview {
  position: absolute;
  inset: 0;
  display: grid;
  place-items: center;
  overflow: hidden;
  background: var(--thumb);
}

.package-preview:has(.preview-main) {
  background: var(--bg-base);
}

/* 底层柔光衬底：填满横框两侧留白，消除死黑割裂感 */
.preview-backdrop {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: cover;
  transform: scale(1.16);
  filter: blur(18px) saturate(140%) brightness(0.54);
  opacity: 0.72;
  pointer-events: none;
}

.preview-main {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: contain;
  object-position: center;
  transition: transform var(--duration-slow) var(--ease);
}

.package-card:not(.loading):hover .preview-main {
  transform: scale(1.03);
}

.image-placeholder {
  color: var(--text-image-placeholder);
  margin-bottom: var(--space-6);
}

/* 底部悬浮清透暗渐变流体铭牌 */
.package-info {
  position: absolute;
  inset: auto 0 0 0;
  z-index: 2;
  padding: var(--space-6) var(--space-3) var(--space-3);
  background: var(--card-scrim-gradient);
  pointer-events: none;
}

.package-title-clip {
  overflow: hidden;
  min-width: 0;
}

.package-info strong {
  display: block;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: var(--text-base);
  font-weight: var(--font-semibold);
  color: var(--card-scrim-text);
}

.package-meta {
  display: flex;
  justify-content: space-between;
  gap: var(--space-2);
  font-size: var(--text-caption);
  color: var(--card-scrim-meta);
  margin-top: 2px;
}

.package-meta span:first-child {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.package-meta span:last-child {
  flex-shrink: 0;
  font-family: var(--font-mono);
}

.card-hit-target {
  position: absolute;
  inset: 0;
  z-index: 1;
  width: 100%;
  height: 100%;
  border-radius: inherit;
}

.package-type,
.package-disabled,
.package-missing,
.package-favorite,
.package-new {
  display: inline-flex;
  align-items: center;
  gap: var(--space-1);
  min-height: 22px;
  padding: 0 var(--space-2);
  border-radius: var(--radius-full);
  font-size: var(--text-xs);
  font-weight: var(--font-medium);
  pointer-events: none;
}

.package-badges {
  position: absolute;
  top: var(--space-2);
  right: var(--space-2);
  z-index: 3;
  display: flex;
  align-items: center;
  gap: var(--space-1);
}

.package-type {
  position: absolute;
  top: var(--space-2);
  left: var(--space-2);
  z-index: 2;
  color: var(--card-scrim-text);
}

.package-type span {
  width: 6px;
  height: 6px;
  border-radius: var(--radius-full);
  background: var(--type-color);
}

.package-missing {
  background: var(--color-warning);
  color: var(--color-warning-ink);
}

.package-disabled {
  background: var(--material-chip);
  box-shadow: var(--surface-outline);
  color: var(--card-scrim-meta);
}

.package-card.is-disabled .preview-main {
  filter: grayscale(0.7) opacity(0.72);
}

.package-favorite {
  pointer-events: auto;
  background: var(--material-chip);
  box-shadow: var(--surface-outline);
  color: var(--accent-secondary);
  padding: var(--space-1);
}

.package-favorite :deep(path) {
  fill: currentColor;
}

.package-new {
  background: var(--accent-fill);
  color: var(--accent-ink);
}

.package-check {
  position: absolute;
  z-index: 3;
  top: var(--space-2);
  right: var(--space-2);
  display: grid;
  place-items: center;
  width: 22px;
  height: 22px;
  border-radius: var(--radius-full);
  background: var(--material-chip);
}

.package-check input {
  width: 22px;
  height: 22px;
  border-radius: var(--radius-full);
  border: 2px solid var(--card-scrim-text);
  background: var(--material-chip);
  margin: 0;
  animation: none;
}

.package-check input:checked {
  background: var(--accent-fill);
  border-color: var(--accent-fill);
}

.package-check input::after {
  left: 6px;
  top: 3px;
}

.package-check.checked {
  background: var(--accent-fill);
  color: var(--accent-ink);
  box-shadow: none;
}

/* 右下角悬浮快捷操作：悬停轻盈上浮，预览图始终通透明亮 */
.package-hover {
  position: absolute;
  right: 10px;
  bottom: 54px;
  z-index: 4;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 4px;
  border-radius: var(--radius-full);
  opacity: 0;
  visibility: hidden;
  transform: translate3d(0, 6px, 0) scale(0.95);
  pointer-events: none;
  transition:
    opacity var(--duration-fast) var(--ease-out),
    transform var(--duration-base) var(--ease-spring-snappy),
    visibility var(--duration-fast) var(--ease-out);
}

.package-card:hover .package-hover,
.package-card:focus-within .package-hover {
  opacity: 1;
  visibility: visible;
  transform: translate3d(0, 0, 0) scale(1);
}

.package-hover :deep(button) {
  pointer-events: auto;
  border-radius: var(--radius-full);
}

.package-hover .package-play {
  width: 30px;
  height: 30px;
  border-radius: var(--radius-full);
}

.image-action {
  color: var(--card-scrim-text);
}

.image-action:hover:not(:disabled) {
  background: var(--bg-ghost-hover);
  color: var(--card-scrim-text);
}

.skeleton {
  display: block;
  height: 10px;
  margin-bottom: var(--space-2);
  width: 80%;
  border-radius: var(--radius-full);
  background: var(--bg-active);
}

.skeleton.short {
  width: 50%;
}

.loading .package-preview {
  background: var(--bg-elevated);
}
</style>
