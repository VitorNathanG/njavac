import crates.Crate;

public class ArgumentsOfRawMember {
    void run() {
        Object slot = new Crate<String>().new Slot<Integer>();
        slot = new Crate().new Slot<Integer>(); // error: NJS0001
    }
}
