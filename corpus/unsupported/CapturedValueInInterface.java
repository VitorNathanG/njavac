public class CapturedValueInInterface {
    static void run(int captured) {
        class Local {
            int read() {
                return captured;
            }
        }
        interface Reader {
            default int read() {
                return new Local().read(); // error: NJS1001
            }
        }
        System.out.println(new Reader() {}.read());
    }

    public static void main(String[] args) {
        run(1);
    }
}
