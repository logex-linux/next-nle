/** One schema field → one control. Commit semantics: input = live draft, commit = one EditorCommand. */
import { useEffect, useState } from 'react';
import { formatSchemaErrors, validateSchema, type SchemaNode } from '@next-nle/motion-engine';
import { Button, ColorInput, CommitText, Field, IconButton, ScrubSlider, Segmented, Select, Toggle } from '../design-system/components';
import { Icon } from '../design-system/Icon';
import type { Control, FieldSpec } from './schema-controls';

type Commit = (value: unknown) => void;

function errorsFor(schema: SchemaNode, value: unknown): string | null {
  const errors = validateSchema(schema, value);
  return errors.length ? formatSchemaErrors(errors.slice(0, 2)) : null;
}

function pct(v: number): string {
  return `${(v * 100).toFixed(0)}%`;
}

export function ControlField({ field, value, committed, onInput, onCommit }: { field: FieldSpec; value: unknown; committed?: unknown; onInput: (v: unknown) => void; onCommit: Commit }) {
  const error = errorsFor(field.schema, committed ?? value);
  return (
    <Field label={field.title} hint={field.description} error={error ?? undefined}>
      <ControlBody control={field.control} schema={field.schema} value={value} committed={committed} onInput={onInput} onCommit={onCommit} />
    </Field>
  );
}

function ControlBody({ control, schema, value, committed, onInput, onCommit }: { control: Control; schema: SchemaNode; value: unknown; committed?: unknown; onInput: (v: unknown) => void; onCommit: Commit }) {
  switch (control.kind) {
    case 'text': {
      const text = typeof value === 'string' ? value : value == null ? '' : String(value);
      return (
        <CommitText
          value={text}
          committed={typeof committed === 'string' ? committed : text}
          label={schema.title ?? 'text'}
          multiline={control.multiline}
          maxLength={control.maxLength}
          mono={control.mono}
          onInput={(v) => onInput(v)}
          onCommit={(v) => onCommit(v)}
        />
      );
    }
    case 'color':
      return <ColorInput value={typeof value === 'string' ? value : '#5B87FF'} label={schema.title ?? 'color'} onCommit={(v) => onCommit(v)} />;
    case 'number': {
      const n = typeof value === 'number' ? value : scheduleFallback(schema);
      if (control.slider) {
        return (
          <ScrubSlider
            value={clamp(n, control.min, control.max)}
            min={control.min}
            max={control.max}
            step={control.step}
            label={schema.title ?? 'number'}
            format={control.integer ? undefined : (v) => String(Number(v.toFixed(3)))}
            onInput={(v) => onInput(v)}
            onCommit={(v) => onCommit(v)}
          />
        );
      }
      return (
        <CommitText
          value={String(n)}
          label={schema.title ?? 'number'}
          mono
          onCommit={(v) => {
            const parsed = Number(v);
            if (Number.isFinite(parsed)) onCommit(control.integer ? Math.round(parsed) : parsed);
          }}
        />
      );
    }
    case 'enum': {
      const current = typeof value === 'string' ? value : control.options[0] ?? '';
      if (control.segmented) {
        return (
          <Segmented
            label={schema.title ?? 'option'}
            value={current}
            options={control.options.map((o) => ({ value: o, label: o }))}
            onChange={(v) => onCommit(v)}
          />
        );
      }
      if (control.palette) {
        return (
          <span className="palette-row">
            {control.options.map((option) => (
              <button
                key={option}
                type="button"
                className={`palette-chip${option === current ? ' is-on' : ''}`}
                title={option}
                onClick={() => onCommit(option)}
              >
                <span className={`palette-swatch palette-${option}`} />
                {option}
              </button>
            ))}
          </span>
        );
      }
      return <Select label={schema.title ?? 'option'} value={current} options={control.options.map((o) => ({ value: o, label: o }))} onChange={(v) => onCommit(v)} />;
    }
    case 'boolean':
      return (
        <span className="inline-toggle">
          <Toggle checked={value === true} label={schema.title ?? 'toggle'} onChange={(v) => onCommit(v)} />
          <span className="text-3">{value === true ? '开' : '关'}</span>
        </span>
      );
    case 'rect':
      return <RectControl value={value} onInput={onInput} onCommit={onCommit} />;
    case 'object':
      return <ObjectControl fields={control.fields} value={value} onInput={onInput} onCommit={onCommit} />;
    case 'list':
      return <ListControl control={control} value={Array.isArray(value) ? value : []} onCommit={onCommit} />;
    case 'json':
      return <JsonControl schema={schema} value={value} onCommit={onCommit} />;
  }
}

function scheduleFallback(schema: SchemaNode): number {
  return typeof schema.default === 'number' ? schema.default : (schema.minimum ?? 0);
}

function clamp(v: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, v));
}

function RectControl({ value, onInput, onCommit }: { value: unknown; onInput: (v: unknown) => void; onCommit: Commit }) {
  const rect = (value && typeof value === 'object' ? value : {}) as Record<string, number>;
  const set = (key: string, v: number, commit: boolean) => {
    const next = { x: rect.x ?? 0, y: rect.y ?? 0, width: rect.width ?? 0.2, height: rect.height ?? 0.2, [key]: v };
    if (commit) onCommit(next);
    else onInput(next);
  };
  return (
    <div className="rect-grid">
      {(
        [
          ['x', 'X', 0, 1, 0.01],
          ['y', 'Y', 0, 1, 0.01],
          ['width', 'W', 0.01, 1, 0.01],
          ['height', 'H', 0.01, 1, 0.01],
        ] as const
      ).map(([key, label, min, max, step]) => (
        <Field key={key} label={label}>
          <ScrubSlider
            value={clamp(typeof rect[key] === 'number' ? rect[key] : min, min, max)}
            min={min}
            max={max}
            step={step}
            label={label}
            format={pct}
            onInput={(v) => set(key, v, false)}
            onCommit={(v) => set(key, v, true)}
          />
        </Field>
      ))}
    </div>
  );
}

function ObjectControl({ fields, value, onInput, onCommit }: { fields: FieldSpec[]; value: unknown; onInput: (v: unknown) => void; onCommit: Commit }) {
  const obj = (value && typeof value === 'object' ? value : {}) as Record<string, unknown>;
  return (
    <div className="nested-fields">
      {fields.map((f) => (
        <ControlField
          key={f.key}
          field={f}
          value={obj[f.key]}
          committed={obj[f.key]}
          onInput={(v) => onInput({ ...obj, [f.key]: v })}
          onCommit={(v) => onCommit({ ...obj, [f.key]: v })}
        />
      ))}
    </div>
  );
}

function ListControl({ control, value, onCommit }: { control: Extract<Control, { kind: 'list' }>; value: unknown[]; onCommit: Commit }) {
  const commit = (next: unknown[]) => onCommit(next);
  return (
    <div className="list-fields">
      {value.map((item, i) => (
        <div className="list-row" key={i}>
          <ControlBody
            control={control.item}
            schema={{}}
            value={item}
            committed={item}
            onInput={() => {}}
            onCommit={(v) => commit(value.map((x, j) => (j === i ? v : x)))}
          />
          <IconButton icon="chevronRight" label="Move down" disabled={i >= value.length - 1} onClick={() => commit(value.map((x, j) => (j === i ? value[i + 1] : j === i + 1 ? value[i] : x)))} />
          <IconButton icon="trash" label="Remove item" disabled={value.length <= control.minItems} onClick={() => commit(value.filter((_, j) => j !== i))} />
        </div>
      ))}
      <div className="list-add">
        <Button size="sm" variant="ghost" icon="plus" disabled={value.length >= control.maxItems} onClick={() => commit([...value, structuredClone(control.itemDefault)])}>
          添加
        </Button>
      </div>
    </div>
  );
}

function JsonControl({ schema, value, onCommit }: { schema: SchemaNode; value: unknown; onCommit: Commit }) {
  const [text, setText] = useState(() => JSON.stringify(value ?? null, null, 2));
  const [error, setError] = useState<string | null>(null);
  useEffect(() => setText(JSON.stringify(value ?? null, null, 2)), [value]);
  const parsedError = errorsFor(schema, value);
  return (
    <div className="json-control">
      <textarea
        className="input json-editor"
        aria-label={schema.title ?? 'JSON value'}
        value={text}
        onChange={(e) => {
          setText(e.target.value);
          try {
            const parsed = JSON.parse(e.target.value);
            setError(null);
            onCommit(parsed);
          } catch (err) {
            setError((err as Error).message);
          }
        }}
        spellCheck={false}
      />
      {(error || parsedError) && (
        <span className="field-error">
          <Icon name="warning" size={11} /> {error ?? parsedError}
        </span>
      )}
    </div>
  );
}
