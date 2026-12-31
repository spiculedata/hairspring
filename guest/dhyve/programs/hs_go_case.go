// What an ordinary Go program does, for the filter of a Compose guest: threads, a child process, and a web server on loopback. Built for
// amd64 and for 386, so it is the 32-bit program of the tests too. Standard library only, no C.
package main

import (
	"fmt"
	"io"
	"net"
	"net/http"
	"os/exec"
	"runtime"
	"sync"
	"time"
)

func main() {
	var wg sync.WaitGroup
	sums := make(chan int, 8)
	for i := 0; i < 8; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			runtime.LockOSThread()
			time.Sleep(10 * time.Millisecond)
			sums <- i * i
		}()
	}
	wg.Wait()
	close(sums)
	sum := 0
	for n := range sums {
		sum += n
	}
	child, err := exec.Command("/bin/echo", "child").Output()
	fmt.Printf("%s threads %d %s", runtime.GOARCH, sum, child)
	if err != nil {
		panic(err)
	}
	l, err := net.Listen("tcp", "127.0.0.1:8080")
	if err != nil {
		panic(err)
	}
	go func() {
		_ = http.Serve(l, http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) { _, _ = io.WriteString(w, "ok") }))
	}()
	r, err := http.Get("http://127.0.0.1:8080/")
	if err != nil {
		panic(err)
	}
	body, err := io.ReadAll(r.Body)
	fmt.Println(runtime.GOARCH, "http", string(body), err)
}
