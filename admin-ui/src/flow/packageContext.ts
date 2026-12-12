import type { InjectionKey, Ref } from 'vue'

export const flowPackage: InjectionKey<Readonly<Ref<string>>> = Symbol('flow package')
