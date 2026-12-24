public class CapturedFieldName {
    static int read(int captured) {
        class Local { // javac: error
            int val$captured = 1;

            int sum() {
                return captured + val$captured;
            }
        }
        return new Local().sum();
    }

    public static void main(String[] args) {
        System.out.println(read(4));
    }
}
