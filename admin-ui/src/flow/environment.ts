import type { InjectionKey, Ref } from 'vue'

export const editorEnvironment: InjectionKey<Readonly<Ref<string>>> = Symbol('editorEnvironment')
