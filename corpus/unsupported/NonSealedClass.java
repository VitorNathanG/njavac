non-sealed class NonSealedClass extends NonSealedParent {} // error: NJP1001

sealed class NonSealedParent permits NonSealedClass {}
