public class CompareLocalClasses {
    public static void main(String[] args) {
        class One {
        }
        class Two {
        }
        System.out.println(One.class == Two.class); // error: NJS0001
    }
}
