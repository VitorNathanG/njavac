public class QualifiedSuper {
    class Inner {
        int hash() {
            return QualifiedSuper.super.hashCode(); // error: NJS1001
        }
    }
}
