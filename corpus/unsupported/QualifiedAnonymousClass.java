public class QualifiedAnonymousClass {
    class Inner {
        int read() {
            return 1;
        }
    }

    public static void main(String[] args) {
        QualifiedAnonymousClass outer = new QualifiedAnonymousClass();
        System.out.println(outer.new Inner() { // error: NJP1001
            int read() {
                return 2;
            }
        }.read());
    }
}
