<script lang="ts">
  import { tr, type Lang } from '../../i18n';
  import type {
    FileAnnotation,
    InkColor,
    InkStroke,
    NormalizedRect,
    TextNoteFontFamily,
  } from '../../types';
  import {
    INK_COLORS,
    type TextBoxCorner,
    canonicalRectToViewportRect,
    inkStrokeCssColor,
    resolveVisualNoteRect,
    strokeToViewportSvgPath,
    textNoteCssColor,
    textNoteFontCssFamily,
  } from '../../viewerInkUtils';
  import Icon from '../Icon.svelte';
  import MathMarkdown from '../MathMarkdown.svelte';
  import {
    TEXT_BOX_FONT_SIZES,
    type ActiveTextBoxState,
    type InkTool,
    type PageColorMode,
    type SavedInkRenderPath,
    type TextBoxTransformState,
    type TextCreateDragState,
  } from './viewerTypes';

  interface Props {
    lang: Lang;
    pageOrd: number;
    slotWidth: number;
    slotHeight: number;
    slotScale: number;
    rotationDeg: number;
    colorMode: PageColorMode;
    hideAnnotations: boolean;
    inkMode: boolean;
    inkTool: InkTool;
    inkTouchScrolls: boolean;
    savedInkPaths: SavedInkRenderPath[];
    pendingInkPaths: SavedInkRenderPath[];
    liveStroke: InkStroke | null;
    erasedPreviewIds: Set<string>;
    textCreateDrag: TextCreateDragState | null;
    visualNotes: FileAnnotation[];
    activeTextBox: ActiveTextBoxState | null;
    selectedTextBoxId: number | null;
    boxTransform: TextBoxTransformState | null;
    getNoteFontFamily: (ann: FileAnnotation) => TextNoteFontFamily;
    getNoteFontSizePt: (ann: FileAnnotation) => number;
    onInkPointerDown: (pageOrd: number, e: PointerEvent) => void;
    onInkPointerMove: (pageOrd: number, e: PointerEvent) => void;
    onInkPointerUp: (pageOrd: number, e: PointerEvent) => void;
    onCommitActiveTextBox: () => Promise<void>;
    onCancelDraftTextBox: () => void;
    onEnterEditTextBox: (ann: FileAnnotation) => void;
    onStartTextBoxTransform: (
      mode: 'move' | 'resize',
      pageOrd: number,
      annotationId: number | null,
      startVpRect: NormalizedRect,
      e: PointerEvent,
      opts?: { corner?: TextBoxCorner; fromBody?: boolean }
    ) => void;
    onTextBoxTransformMove: (e: PointerEvent) => void;
    onTextBoxTransformUp: (e: PointerEvent, ann?: FileAnnotation) => Promise<void>;
    onCancelTextBoxTransform: () => void;
    onSelectTextFontFamily: (family: TextNoteFontFamily) => void;
    onChangeTextFontSizePt: (sizePt: number) => void;
    onSelectToolbarColor: (color: InkColor) => void;
    onDeleteVisualTextBox: (annId: number) => void;
  }

  let {
    lang,
    pageOrd,
    slotWidth,
    slotHeight,
    slotScale,
    rotationDeg,
    colorMode,
    hideAnnotations,
    inkMode,
    inkTool,
    inkTouchScrolls,
    savedInkPaths,
    pendingInkPaths,
    liveStroke,
    erasedPreviewIds,
    textCreateDrag,
    visualNotes,
    activeTextBox,
    selectedTextBoxId,
    boxTransform,
    getNoteFontFamily,
    getNoteFontSizePt,
    onInkPointerDown,
    onInkPointerMove,
    onInkPointerUp,
    onCommitActiveTextBox,
    onCancelDraftTextBox,
    onEnterEditTextBox,
    onStartTextBoxTransform,
    onTextBoxTransformMove,
    onTextBoxTransformUp,
    onCancelTextBoxTransform,
    onSelectTextFontFamily,
    onChangeTextFontSizePt,
    onSelectToolbarColor,
    onDeleteVisualTextBox,
  }: Props = $props();

  const shortSidePx = $derived(Math.min(slotWidth, slotHeight));
  const isNight = $derived(colorMode === 'night');
  const passThroughToPen = $derived(inkMode && inkTool !== 'text');
  const newDraftBox = $derived(
    activeTextBox && activeTextBox.annotationId === null && activeTextBox.pageOrd === pageOrd
      ? activeTextBox
      : null
  );

  function autoFocusTextBox(node: HTMLTextAreaElement) {
    queueMicrotask(() => {
      try {
        node.focus({ preventScroll: true });
        const len = node.value.length;
        node.setSelectionRange(len, len);
      } catch {
        // Ignore focus errors on detached elements
      }
    });
  }
</script>

<!-- Saved & pending vector handwritten ink annotations (memoized paths) -->
{#if !hideAnnotations && (savedInkPaths.length > 0 || pendingInkPaths.length > 0)}
  <svg
    class="ink-layer"
    viewBox="0 0 1000 1000"
    preserveAspectRatio="none"
    aria-hidden="true"
  >
    {#each savedInkPaths as sp (sp.id)}
      {#if !erasedPreviewIds.has(sp.id)}
        <path
          d={sp.d}
          fill="none"
          stroke={inkStrokeCssColor(sp.color, isNight)}
          stroke-width={Math.max(1.2, sp.widthNorm * shortSidePx)}
          stroke-linecap="round"
          stroke-linejoin="round"
          stroke-opacity={sp.isHighlighter ? 0.34 : 0.95}
          vector-effect="non-scaling-stroke"
        />
      {/if}
    {/each}
    {#each pendingInkPaths as sp (sp.id)}
      <path
        d={sp.d}
        fill="none"
        stroke={inkStrokeCssColor(sp.color, isNight)}
        stroke-width={Math.max(1.2, sp.widthNorm * shortSidePx)}
        stroke-linecap="round"
        stroke-linejoin="round"
        stroke-opacity={sp.isHighlighter ? 0.34 : 0.95}
        vector-effect="non-scaling-stroke"
      />
    {/each}
  </svg>
{/if}

{#if !hideAnnotations && liveStroke}
  <svg
    class="ink-layer ink-live-layer"
    viewBox="0 0 1000 1000"
    preserveAspectRatio="none"
    aria-hidden="true"
  >
    <path
      d={strokeToViewportSvgPath(liveStroke, rotationDeg)}
      fill="none"
      stroke={inkStrokeCssColor(liveStroke.color, isNight)}
      stroke-width={Math.max(1.2, liveStroke.width_norm * shortSidePx)}
      stroke-linecap="round"
      stroke-linejoin="round"
      stroke-opacity={liveStroke.tool === 'highlighter' ? 0.34 : 0.95}
      vector-effect="non-scaling-stroke"
    />
  </svg>
{/if}

{#if inkMode}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="ink-capture-overlay"
    class:touch-scroll={inkTouchScrolls && inkTool !== 'text'}
    class:eraser-cursor={inkTool === 'eraser'}
    class:text-cursor={inkTool === 'text'}
    onpointerdown={(e) => onInkPointerDown(pageOrd, e)}
    onpointermove={(e) => onInkPointerMove(pageOrd, e)}
    onpointerup={(e) => onInkPointerUp(pageOrd, e)}
    onpointercancel={(e) => onInkPointerUp(pageOrd, e)}
  >
    {#if textCreateDrag && textCreateDrag.pageOrd === pageOrd}
      {@const tx = Math.min(textCreateDrag.startVx, textCreateDrag.curVx)}
      {@const ty = Math.min(textCreateDrag.startVy, textCreateDrag.curVy)}
      {@const tw = Math.abs(textCreateDrag.curVx - textCreateDrag.startVx)}
      {@const th = Math.abs(textCreateDrag.curVy - textCreateDrag.startVy)}
      {#if tw >= 0.01 || th >= 0.01}
        <div
          class="text-create-drag-box"
          style="left: {tx * 100}%; top: {ty * 100}%; width: {tw * 100}%; height: {th * 100}%;"
        ></div>
      {/if}
    {/if}
  </div>
{/if}

<!-- Resizable & Draggable Visual Virtual Text Boxes directly on the page -->
{#if !hideAnnotations && (visualNotes.length > 0 || newDraftBox)}
  {#each visualNotes as ann (ann.id)}
    {@const isEditing = activeTextBox?.annotationId === ann.id}
    {@const isSelected = isEditing || selectedTextBoxId === ann.id}
    {@const isTransforming = boxTransform?.annotationId === ann.id}
    {@const baseCanon = isEditing && activeTextBox
      ? activeTextBox.canonicalRect
      : resolveVisualNoteRect(ann.rects[0])}
    {@const vr = isTransforming && boxTransform
      ? boxTransform.currentVpRect
      : rotationDeg === 0
        ? baseCanon
        : canonicalRectToViewportRect(baseCanon, rotationDeg)}
    {@const boxColor = (isEditing && activeTextBox ? activeTextBox.color : (ann.color as InkColor)) || 'blue'}
    {@const boxFamily = isEditing && activeTextBox ? activeTextBox.fontFamily : getNoteFontFamily(ann)}
    {@const boxSizePt = isEditing && activeTextBox ? activeTextBox.fontSizePt : getNoteFontSizePt(ann)}
    {@const scaledFontPx = Math.max(8.5, Math.round(boxSizePt * slotScale * 10) / 10)}
    {@const barBelow = vr.y * slotHeight < 36}
    {@const barAlignRight = vr.x > 0.5}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="visual-text-box vtb-{boxColor} mode-{colorMode}"
      class:selected={isSelected}
      class:editing={isEditing}
      class:pass-through={passThroughToPen && !isSelected}
      style="left: {vr.x * 100}%; top: {vr.y * 100}%; width: {vr.w * 100}%; height: {vr.h * 100}%; --vtb-text-color: {textNoteCssColor(boxColor, isNight)}; --vtb-font-family: {textNoteFontCssFamily(boxFamily)}; --vtb-font-size: {scaledFontPx}px;"
      onpointerdown={(e) => e.stopPropagation()}
    >
      {#if isEditing && activeTextBox}
        <textarea
          use:autoFocusTextBox
          class="vtb-textarea"
          placeholder={tr(lang, 'textBoxPlaceholder')}
          bind:value={activeTextBox.draft}
          onkeydown={(e) => {
            if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
              e.preventDefault();
              void onCommitActiveTextBox();
            } else if (e.key === 'Escape') {
              e.preventDefault();
              e.stopPropagation();
              void onCommitActiveTextBox();
            }
          }}
        ></textarea>
      {:else}
        <div
          class="vtb-content"
          title={tr(lang, 'pinnedNoteTip')}
          ondblclick={(e) => {
            e.stopPropagation();
            onEnterEditTextBox(ann);
          }}
          onpointerdown={(e) =>
            onStartTextBoxTransform('move', pageOrd, ann.id, vr, e, { fromBody: true })}
          onpointermove={onTextBoxTransformMove}
          onpointerup={(e) => void onTextBoxTransformUp(e, ann)}
          onpointercancel={onCancelTextBoxTransform}
        >
          <MathMarkdown text={ann.note_markdown} compact={true} />
        </div>
      {/if}

      {#if isSelected}
        {#each ['nw', 'ne', 'sw', 'se'] as corner (corner)}
          <div
            class="vtb-corner vtb-corner-{corner}"
            onpointerdown={(e) =>
              onStartTextBoxTransform('resize', pageOrd, ann.id, vr, e, {
                corner: corner as TextBoxCorner,
              })}
            onpointermove={onTextBoxTransformMove}
            onpointerup={(e) => void onTextBoxTransformUp(e, ann)}
            onpointercancel={onCancelTextBoxTransform}
          ></div>
        {/each}

        <div
          class="vtb-mini-bar"
          class:below={barBelow}
          class:align-right={barAlignRight}
          onpointerdown={(e) => e.stopPropagation()}
        >
          <span
            class="vtb-move-grip"
            title={lang === 'en' ? 'Drag to move box' : 'Trascina per spostare il box'}
            onpointerdown={(e) => onStartTextBoxTransform('move', pageOrd, ann.id, vr, e)}
            onpointermove={onTextBoxTransformMove}
            onpointerup={(e) => void onTextBoxTransformUp(e, ann)}
            onpointercancel={onCancelTextBoxTransform}
          ><Icon name="grip-vertical" size={12} /></span>

          <select
            class="vtb-mini-select"
            aria-label="Font"
            value={boxFamily}
            onchange={(e) =>
              onSelectTextFontFamily((e.currentTarget as HTMLSelectElement).value as TextNoteFontFamily)}
          >
            <option value="sans">{tr(lang, 'fontSans')}</option>
            <option value="serif">{tr(lang, 'fontSerif')}</option>
            <option value="mono">{tr(lang, 'fontMono')}</option>
            <option value="hand">{tr(lang, 'fontHand')}</option>
          </select>

          <button
            type="button"
            class="vtb-mini-btn"
            title={lang === 'en' ? 'Smaller text' : 'Riduci testo'}
            onclick={() => onChangeTextFontSizePt(boxSizePt - 1)}
          >A−</button>
          <select
            class="vtb-mini-select vtb-size-select"
            aria-label={lang === 'en' ? 'Font size' : 'Dimensione testo'}
            value={boxSizePt}
            onchange={(e) =>
              onChangeTextFontSizePt(Number((e.currentTarget as HTMLSelectElement).value) || 12)}
          >
            {#if !(TEXT_BOX_FONT_SIZES as readonly number[]).includes(boxSizePt)}
              <option value={boxSizePt}>{boxSizePt}</option>
            {/if}
            {#each TEXT_BOX_FONT_SIZES as sz}
              <option value={sz}>{sz}</option>
            {/each}
          </select>
          <button
            type="button"
            class="vtb-mini-btn"
            title={lang === 'en' ? 'Larger text' : 'Ingrandisci testo'}
            onclick={() => onChangeTextFontSizePt(boxSizePt + 1)}
          >A+</button>

          <div class="vtb-mini-colors">
            {#each INK_COLORS as c}
              <button
                type="button"
                class="vtb-color-dot"
                class:active={boxColor === c.id}
                style="background: {c.hex};"
                title={lang === 'en' ? c.labelEn : c.labelIt}
                onclick={() => onSelectToolbarColor(c.id)}
              ></button>
            {/each}
          </div>

          {#if isEditing}
            <button
              type="button"
              class="vtb-mini-btn primary"
              title={tr(lang, 'save')}
              onclick={() => void onCommitActiveTextBox()}
            ><Icon name="check" size={12} strokeWidth={2.3} /></button>
          {:else}
            <button
              type="button"
              class="vtb-mini-btn"
              title={lang === 'en' ? 'Edit text' : 'Modifica testo'}
              onclick={() => onEnterEditTextBox(ann)}
            ><Icon name="edit" size={12} /></button>
          {/if}
          <button
            type="button"
            class="vtb-mini-btn danger"
            title={lang === 'en' ? 'Delete note' : 'Elimina nota'}
            onclick={() => onDeleteVisualTextBox(ann.id)}
          ><Icon name="trash" size={12} /></button>
        </div>
      {/if}
    </div>
  {/each}

  <!-- Newly created unsaved visual text box being typed directly on the page -->
  {#if newDraftBox}
    {@const isTransformingNew =
      boxTransform?.annotationId === null && boxTransform.pageOrd === pageOrd}
    {@const vr = isTransformingNew && boxTransform
      ? boxTransform.currentVpRect
      : rotationDeg === 0
        ? newDraftBox.canonicalRect
        : canonicalRectToViewportRect(newDraftBox.canonicalRect, rotationDeg)}
    {@const scaledFontPx = Math.max(8.5, Math.round(newDraftBox.fontSizePt * slotScale * 10) / 10)}
    {@const barBelow = vr.y * slotHeight < 36}
    {@const barAlignRight = vr.x > 0.5}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="visual-text-box vtb-{newDraftBox.color} mode-{colorMode} selected editing"
      style="left: {vr.x * 100}%; top: {vr.y * 100}%; width: {vr.w * 100}%; height: {vr.h * 100}%; --vtb-text-color: {textNoteCssColor(newDraftBox.color, isNight)}; --vtb-font-family: {textNoteFontCssFamily(newDraftBox.fontFamily)}; --vtb-font-size: {scaledFontPx}px;"
      onpointerdown={(e) => e.stopPropagation()}
    >
      <textarea
        use:autoFocusTextBox
        class="vtb-textarea"
        placeholder={tr(lang, 'textBoxPlaceholder')}
        bind:value={newDraftBox.draft}
        onkeydown={(e) => {
          if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
            e.preventDefault();
            void onCommitActiveTextBox();
          } else if (e.key === 'Escape') {
            e.preventDefault();
            e.stopPropagation();
            onCancelDraftTextBox();
          }
        }}
      ></textarea>

      {#each ['nw', 'ne', 'sw', 'se'] as corner (corner)}
        <div
          class="vtb-corner vtb-corner-{corner}"
          onpointerdown={(e) =>
            onStartTextBoxTransform('resize', pageOrd, null, vr, e, {
              corner: corner as TextBoxCorner,
            })}
          onpointermove={onTextBoxTransformMove}
          onpointerup={(e) => void onTextBoxTransformUp(e)}
          onpointercancel={onCancelTextBoxTransform}
        ></div>
      {/each}

      <div
        class="vtb-mini-bar"
        class:below={barBelow}
        class:align-right={barAlignRight}
        onpointerdown={(e) => e.stopPropagation()}
      >
        <span
          class="vtb-move-grip"
          title={lang === 'en' ? 'Drag to move box' : 'Trascina per spostare il box'}
          onpointerdown={(e) => onStartTextBoxTransform('move', pageOrd, null, vr, e)}
          onpointermove={onTextBoxTransformMove}
          onpointerup={(e) => void onTextBoxTransformUp(e)}
          onpointercancel={onCancelTextBoxTransform}
        ><Icon name="grip-vertical" size={12} /></span>

        <select
          class="vtb-mini-select"
          aria-label="Font"
          value={newDraftBox.fontFamily}
          onchange={(e) =>
            onSelectTextFontFamily((e.currentTarget as HTMLSelectElement).value as TextNoteFontFamily)}
        >
          <option value="sans">{tr(lang, 'fontSans')}</option>
          <option value="serif">{tr(lang, 'fontSerif')}</option>
          <option value="mono">{tr(lang, 'fontMono')}</option>
          <option value="hand">{tr(lang, 'fontHand')}</option>
        </select>

        <button
          type="button"
          class="vtb-mini-btn"
          onclick={() => onChangeTextFontSizePt(newDraftBox.fontSizePt - 1)}
        >A−</button>
        <select
          class="vtb-mini-select vtb-size-select"
          aria-label={lang === 'en' ? 'Font size' : 'Dimensione testo'}
          value={newDraftBox.fontSizePt}
          onchange={(e) =>
            onChangeTextFontSizePt(Number((e.currentTarget as HTMLSelectElement).value) || 12)}
        >
          {#if !(TEXT_BOX_FONT_SIZES as readonly number[]).includes(newDraftBox.fontSizePt)}
            <option value={newDraftBox.fontSizePt}>{newDraftBox.fontSizePt}</option>
          {/if}
          {#each TEXT_BOX_FONT_SIZES as sz}
            <option value={sz}>{sz}</option>
          {/each}
        </select>
        <button
          type="button"
          class="vtb-mini-btn"
          onclick={() => onChangeTextFontSizePt(newDraftBox.fontSizePt + 1)}
        >A+</button>

        <div class="vtb-mini-colors">
          {#each INK_COLORS as c}
            <button
              type="button"
              class="vtb-color-dot"
              class:active={newDraftBox.color === c.id}
              style="background: {c.hex};"
              title={lang === 'en' ? c.labelEn : c.labelIt}
              onclick={() => onSelectToolbarColor(c.id)}
            ></button>
          {/each}
        </div>

        <button
          type="button"
          class="vtb-mini-btn primary"
          title={tr(lang, 'save')}
          onclick={() => void onCommitActiveTextBox()}
        ><Icon name="check" size={12} strokeWidth={2.3} /></button>
        <button
          type="button"
          class="vtb-mini-btn danger"
          title={tr(lang, 'cancel')}
          onclick={onCancelDraftTextBox}
        ><Icon name="x" size={12} /></button>
      </div>
    </div>
  {/if}
{/if}

<style>
  .ink-layer {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    pointer-events: none;
    z-index: 5;
  }
  .ink-capture-overlay {
    position: absolute;
    inset: 0;
    z-index: 9;
    cursor: crosshair;
    touch-action: none;
    user-select: none;
    -webkit-user-select: none;
  }
  .ink-capture-overlay.touch-scroll {
    touch-action: pan-x pan-y pinch-zoom;
  }
  .ink-capture-overlay.eraser-cursor {
    cursor: cell;
  }
  .ink-capture-overlay.text-cursor {
    cursor: text;
  }
  .text-create-drag-box {
    position: absolute;
    border: 1.5px dashed var(--accent);
    background: rgba(59, 130, 246, 0.1);
    border-radius: 4px;
    pointer-events: none;
  }
  .visual-text-box {
    position: absolute;
    z-index: 11;
    box-sizing: border-box;
    border-radius: 5px;
    border: 1px dashed transparent;
    background: rgba(255, 255, 255, 0.76);
    backdrop-filter: blur(1px);
    box-shadow: 0 1px 3px rgba(15, 23, 42, 0.08);
    display: flex;
    flex-direction: column;
    transition: border-color 0.12s, background 0.12s, box-shadow 0.12s;
  }
  .visual-text-box.mode-sepia {
    background: rgba(247, 240, 224, 0.82);
  }
  .visual-text-box.mode-night {
    background: rgba(26, 31, 40, 0.84);
  }
  .visual-text-box.pass-through {
    pointer-events: none;
  }
  .visual-text-box:hover {
    border-color: rgba(100, 116, 139, 0.55);
  }
  .visual-text-box.vtb-blue {
    border-left: 2.5px solid #3b82f6;
  }
  .visual-text-box.vtb-yellow {
    border-left: 2.5px solid #eab308;
  }
  .visual-text-box.vtb-green {
    border-left: 2.5px solid #22c55e;
  }
  .visual-text-box.vtb-pink {
    border-left: 2.5px solid #ec4899;
  }
  .visual-text-box.vtb-red {
    border-left: 2.5px solid #dc2626;
  }
  .visual-text-box.vtb-ink {
    border-left: 2.5px solid #475569;
  }
  .visual-text-box.selected {
    z-index: 22;
    border: 1.5px solid var(--accent);
    background: rgba(255, 255, 255, 0.92);
    box-shadow: 0 4px 16px rgba(15, 23, 42, 0.18);
  }
  .visual-text-box.mode-sepia.selected {
    background: rgba(248, 242, 228, 0.95);
  }
  .visual-text-box.mode-night.selected {
    background: rgba(28, 33, 43, 0.95);
  }
  .vtb-content {
    width: 100%;
    height: 100%;
    padding: 4px 6px;
    box-sizing: border-box;
    overflow-y: auto;
    overflow-x: hidden;
    overflow-wrap: anywhere;
    cursor: grab;
    touch-action: none;
    color: var(--vtb-text-color);
    font-family: var(--vtb-font-family);
    font-size: var(--vtb-font-size);
    line-height: 1.32;
  }
  .vtb-content:active {
    cursor: grabbing;
  }
  .vtb-content :global(.math-md) {
    font-family: inherit !important;
    font-size: inherit !important;
    line-height: inherit !important;
    color: inherit !important;
  }
  .vtb-content :global(.math-md p) {
    margin: 0 0 0.25em;
  }
  .vtb-content :global(.math-md p:last-child) {
    margin-bottom: 0;
  }
  .vtb-textarea {
    width: 100%;
    height: 100%;
    margin: 0;
    padding: 4px 6px;
    box-sizing: border-box;
    border: none;
    outline: none;
    resize: none;
    background: transparent;
    color: var(--vtb-text-color);
    font-family: var(--vtb-font-family);
    font-size: var(--vtb-font-size);
    line-height: 1.32;
    overflow-y: auto;
  }
  .vtb-corner {
    position: absolute;
    width: 10px;
    height: 10px;
    box-sizing: border-box;
    border-radius: 2px;
    background: #ffffff;
    border: 2px solid var(--accent);
    box-shadow: 0 1px 3px rgba(0, 0, 0, 0.25);
    z-index: 25;
    touch-action: none;
  }
  .vtb-corner-nw {
    top: -5px;
    left: -5px;
    cursor: nwse-resize;
  }
  .vtb-corner-ne {
    top: -5px;
    right: -5px;
    cursor: nesw-resize;
  }
  .vtb-corner-sw {
    bottom: -5px;
    left: -5px;
    cursor: nesw-resize;
  }
  .vtb-corner-se {
    bottom: -5px;
    right: -5px;
    cursor: nwse-resize;
  }
  .vtb-mini-bar {
    position: absolute;
    bottom: calc(100% + 5px);
    left: 0;
    z-index: 26;
    display: flex;
    align-items: center;
    gap: 3px;
    padding: 3px 5px;
    border-radius: 7px;
    background: var(--bg-panel);
    border: 1px solid var(--accent);
    box-shadow: 0 6px 20px rgba(0, 0, 0, 0.26);
    white-space: nowrap;
  }
  .vtb-mini-bar.below {
    bottom: auto;
    top: calc(100% + 5px);
  }
  .vtb-mini-bar.align-right {
    left: auto;
    right: 0;
  }
  .vtb-move-grip {
    cursor: grab;
    padding: 0 3px;
    font-size: 11px;
    color: var(--text-muted);
    user-select: none;
    touch-action: none;
  }
  .vtb-move-grip:active {
    cursor: grabbing;
  }
  .vtb-mini-select {
    height: 21px;
    padding: 0 3px;
    font-size: 10.5px;
    font-weight: 600;
    border-radius: 4px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
  }
  .vtb-size-select {
    width: 42px;
  }
  .vtb-mini-btn {
    height: 21px;
    min-width: 21px;
    padding: 0 4px;
    font-size: 10.5px;
    font-weight: 600;
    border-radius: 4px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }
  .vtb-mini-btn.primary {
    background: var(--accent);
    color: #ffffff;
    border-color: var(--accent);
  }
  .vtb-mini-btn.danger {
    color: var(--danger);
  }
  .vtb-mini-colors {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    padding: 0 2px;
  }
  .vtb-color-dot {
    width: 12px;
    height: 12px;
    border-radius: 50%;
    border: 1.5px solid transparent;
    padding: 0;
    cursor: pointer;
  }
  .vtb-color-dot.active {
    border-color: var(--text);
    transform: scale(1.15);
  }
</style>
