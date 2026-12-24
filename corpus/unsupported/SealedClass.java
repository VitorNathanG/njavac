sealed class SealedClass permits Sub { // error: NJP1001
}

final class Sub extends SealedClass {
}
