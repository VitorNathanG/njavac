public class CapturedAssignedInClass {
    public static void main(String[] args) {
        int count = args.length;
        class Local {
            void add() {
                count++; // error: NJS0001
            }
        }
        new Local().add();
        System.out.println(count);
    }
}
