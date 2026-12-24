public class TraceInterfaceCall {
    static int use(CharSequence text) {
        return text
            .subSequence(1, 2)
            .length();
    }

    public static void main(String[] args) {
        System.out.println(use(new Broken()));
    }
}

class Broken
    implements CharSequence {
    public int length() {
        return 1;
    }

    public char charAt(int index) {
        return 'a';
    }

    // Called through a bridge method, whose line is that of the class.
    public String subSequence(int start, int end) {
        return "" + start / (end - 2);
    }
}
