import { forwardRef } from 'react';
import { TextInputBase, type InputHandle, type InputProps } from './input';

export type TextAreaProps = InputProps;
export type TextAreaHandle = InputHandle;

export const TextArea = forwardRef<TextAreaHandle, TextAreaProps>(function TextArea(props, ref) {
  return <TextInputBase {...props} ref={ref} multiline defaultVerticalAlign="start" />;
});
