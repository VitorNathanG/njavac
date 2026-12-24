public class QualifiedThis {
    Object m() {
        return QualifiedThis.this; // error: NJP1001
    }
}
